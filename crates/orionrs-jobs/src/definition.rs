use std::future::Future;
use std::marker::PhantomData;
use std::pin::Pin;
use std::str::FromStr;
use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;
use chrono_tz::Tz;
use croner::Cron;
use orionrs_core::{Error, Result, ResultExt};
use orionrs_mongo::bson::de::DeserializerOptions;
use orionrs_mongo::bson::ser::SerializerOptions;
use orionrs_mongo::bson::{self, Bson, DateTime, Document};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::context::JobContext;
use crate::record::JobType;

pub(crate) type BoxFuture<T> = Pin<Box<dyn Future<Output = T> + Send>>;
type Handler = Arc<dyn Fn(Bson, JobContext) -> BoxFuture<Result<Bson>> + Send + Sync>;
type ErrorHandler = Arc<dyn Fn(&Error, &JobContext) -> OnError + Send + Sync>;

/// What to do after a job fails, like the result of `onError` in dogs.
#[derive(Clone, Debug, PartialEq)]
pub enum OnError {
    /// Run again after this delay, keeping the tries count.
    Retry(Duration),
    /// Run again at this date, keeping the tries count.
    RetryAt(DateTime),
    /// Same as having no `on_error`: recurrent jobs go to their next run, and event jobs run
    /// again when their lock expires (until `max_tries`).
    Dismiss,
}

#[derive(Clone)]
pub(crate) enum Schedule {
    Every(Duration),
    Cron { cron: Arc<Cron>, timezone: Tz },
    Custom(NextRun),
}

type NextRun = Arc<dyn Fn() -> DateTime + Send + Sync>;

impl Schedule {
    /// Like `getNextRunDate` in dogs: the next cron match is strictly after now.
    pub(crate) fn next_run(&self) -> DateTime {
        match self {
            Self::Every(interval) => add(DateTime::now(), *interval),
            Self::Cron { cron, timezone } => {
                let now = Utc::now().with_timezone(timezone);
                match cron.find_next_occurrence(&now, false) {
                    Ok(next) => DateTime::from_millis(next.timestamp_millis()),
                    Err(error) => {
                        tracing::error!(%error, "Unable to find the next cron run, retrying in a minute");
                        add(DateTime::now(), Duration::from_secs(60))
                    }
                }
            }
            Self::Custom(next_run) => next_run(),
        }
    }
}

pub(crate) fn add(date: DateTime, duration: Duration) -> DateTime {
    DateTime::from_millis(date.timestamp_millis().saturating_add(saturating_millis(duration)))
}

/// The duration in milliseconds, as BSON stores them. Saturates absurdly long durations.
pub(crate) fn saturating_millis(duration: Duration) -> i64 {
    i64::try_from(duration.as_millis()).unwrap_or(i64::MAX)
}

#[derive(Clone)]
pub(crate) enum Kind {
    Recurrent { schedule: Schedule, priority: i32 },
    Event { max_tries: Option<u32>, max_parallel: Option<usize> },
}

/// A job defined in Rust. Build it with [`RecurrentJob`] or [`EventJob`].
#[derive(Clone)]
pub struct JobDefinition {
    pub(crate) name: String,
    pub(crate) kind: Kind,
    pub(crate) lock_time: Option<Duration>,
    pub(crate) renew_lock: bool,
    pub(crate) save_executions_for: Option<Duration>,
    pub(crate) on_error: Option<ErrorHandler>,
    pub(crate) handler: Handler,
}

impl std::fmt::Debug for JobDefinition {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("JobDefinition").field("name", &self.name).finish_non_exhaustive()
    }
}

impl JobDefinition {
    pub fn name(&self) -> &str {
        &self.name
    }

    pub(crate) fn job_type(&self) -> JobType {
        match self.kind {
            Kind::Recurrent { .. } => JobType::Recurrent,
            Kind::Event { .. } => JobType::Event,
        }
    }

    pub(crate) fn max_parallel(&self) -> Option<usize> {
        match self.kind {
            Kind::Event { max_parallel, .. } => max_parallel,
            Kind::Recurrent { .. } => None,
        }
    }

    fn new(name: String, kind: Kind, handler: Handler) -> Self {
        Self {
            name,
            kind,
            lock_time: None,
            renew_lock: false,
            save_executions_for: None,
            on_error: None,
            handler,
        }
    }
}

macro_rules! common_options {
    ($($definition:tt)+) => {
        /// Lock for this job instead of `default_lock_time`. Extend it while running with
        /// [`JobContext::extend_lock_time`], or have it renewed with `renew_lock`.
        pub fn lock_time(mut self, lock_time: Duration) -> Self {
            self.$($definition)+.lock_time = Some(lock_time);
            self
        }

        /// Renews the lock every third of the lock time while the handler runs, so jobs that
        /// run longer than it aren't claimed again by another worker. A renewal that fails
        /// (MongoDB unreachable) is retried on the next one. The handler is cancelled (its
        /// future dropped) once the lock is lost: another execution took it, or it expired
        /// without a successful renewal.
        pub fn renew_lock(mut self) -> Self {
            self.$($definition)+.renew_lock = true;
            self
        }

        /// How long executions are kept in `orionjs.jobs_dogs_history`. Default one week,
        /// `Duration::ZERO` disables it.
        pub fn save_executions_for(mut self, duration: Duration) -> Self {
            self.$($definition)+.save_executions_for = Some(duration);
            self
        }

        /// Decides what happens after the handler returns an error.
        pub fn on_error(
            mut self,
            on_error: impl Fn(&Error, &JobContext) -> OnError + Send + Sync + 'static,
        ) -> Self {
            self.$($definition)+.on_error = Some(Arc::new(on_error));
            self
        }
    };
}

/// A job that runs on a schedule, like `createRecurrentJob` in dogs.
///
/// ```
/// use std::time::Duration;
/// use orionrs_jobs::RecurrentJob;
///
/// let cleanup = RecurrentJob::every("cleanup", Duration::from_secs(60), |_context| async {
///     Ok(())
/// });
/// let report = RecurrentJob::cron("dailyReport", "0 9 * * *", "America/Santiago", |_context| async {
///     Ok(serde_json::json!({"sent": 3}))
/// })
/// .unwrap()
/// .priority(50);
/// ```
#[derive(Debug)]
pub struct RecurrentJob(JobDefinition);

impl RecurrentJob {
    pub fn every<F, Fut, R>(name: impl Into<String>, interval: Duration, handler: F) -> Self
    where
        F: Fn(JobContext) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<R>> + Send + 'static,
        R: Serialize,
    {
        Self::new(name.into(), Schedule::Every(interval), handler)
    }

    /// A cron expression (5 fields, or 6 with seconds) evaluated in an IANA timezone.
    pub fn cron<F, Fut, R>(
        name: impl Into<String>,
        expression: &str,
        timezone: &str,
        handler: F,
    ) -> Result<Self>
    where
        F: Fn(JobContext) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<R>> + Send + 'static,
        R: Serialize,
    {
        let cron = Cron::from_str(expression).internal()?;
        let timezone = Tz::from_str(timezone)
            .map_err(|_| Error::internal(format!("Unknown timezone \"{timezone}\"")))?;
        let schedule = Schedule::Cron { cron: Arc::new(cron), timezone };
        schedule.next_run();
        Ok(Self::new(name.into(), schedule, handler))
    }

    /// Runs at the date `next_run` returns, asked after every run, like `getNextRun` in dogs.
    /// For schedules `every` and `cron` can't express.
    ///
    /// ```
    /// use orionrs_jobs::RecurrentJob;
    /// use orionrs_mongo::bson::DateTime;
    ///
    /// // `getNextRun` in dogs: any date the app computes.
    /// fn next_run_date() -> DateTime {
    ///     DateTime::from_millis(DateTime::now().timestamp_millis() + 24 * 60 * 60 * 1000)
    /// }
    ///
    /// let reports = RecurrentJob::with_next_run(
    ///     "sendReports",
    ///     next_run_date,
    ///     |_context| async { Ok(()) },
    /// );
    /// ```
    pub fn with_next_run<F, Fut, R>(
        name: impl Into<String>,
        next_run: impl Fn() -> DateTime + Send + Sync + 'static,
        handler: F,
    ) -> Self
    where
        F: Fn(JobContext) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<R>> + Send + 'static,
        R: Serialize,
    {
        Self::new(name.into(), Schedule::Custom(Arc::new(next_run)), handler)
    }

    fn new<F, Fut, R>(name: String, schedule: Schedule, handler: F) -> Self
    where
        F: Fn(JobContext) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<R>> + Send + 'static,
        R: Serialize,
    {
        let handler: Handler = Arc::new(move |_, context| {
            let future = handler(context);
            Box::pin(async move { future.await.map(|result| to_bson(&result)) })
        });
        let kind = Kind::Recurrent { schedule, priority: 100 };
        Self(JobDefinition::new(name, kind, handler))
    }

    /// Higher runs first. Default 100.
    pub fn priority(mut self, priority: i32) -> Self {
        if let Kind::Recurrent { priority: current, .. } = &mut self.0.kind {
            *current = priority;
        }
        self
    }

    common_options!(0);
}

impl From<RecurrentJob> for JobDefinition {
    fn from(job: RecurrentJob) -> Self {
        job.0
    }
}

/// The params of an event job, named after the job: scheduling them runs the job, wherever it
/// is defined (Rust or the Orionjs app).
///
/// ```
/// #[derive(serde::Serialize, serde::Deserialize)]
/// struct SendEmail {
///     to: String,
/// }
///
/// impl orionrs_jobs::Job for SendEmail {
///     const NAME: &'static str = "sendEmail";
/// }
/// ```
pub trait Job {
    const NAME: &'static str;
}

/// A job that runs once per scheduled event, with typed params, like `createEventJob` in dogs.
/// Its name is the one of its params ([`Job::NAME`]).
///
/// ```
/// use orionrs_jobs::{EventJob, Job};
///
/// #[derive(serde::Serialize, serde::Deserialize)]
/// struct SendEmail {
///     to: String,
/// }
///
/// impl Job for SendEmail {
///     const NAME: &'static str = "sendEmail";
/// }
///
/// let send_email = EventJob::new(|params: SendEmail, context| async move {
///     println!("Sending to {} (try {})", params.to, context.tries());
///     Ok(())
/// })
/// .max_tries(5);
/// ```
pub struct EventJob<P> {
    definition: JobDefinition,
    params: PhantomData<fn(P) -> P>,
}

impl<P> std::fmt::Debug for EventJob<P> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_tuple("EventJob").field(&self.definition).finish()
    }
}

impl<P: Job + DeserializeOwned + 'static> EventJob<P> {
    pub fn new<F, Fut, R>(handler: F) -> Self
    where
        F: Fn(P, JobContext) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<R>> + Send + 'static,
        R: Serialize,
    {
        let handler: Handler =
            Arc::new(move |params, context| match decode_params::<P>(params) {
                Ok(params) => {
                    let future = handler(params, context);
                    Box::pin(async move { future.await.map(|result| to_bson(&result)) })
                }
                Err(error) => {
                    Box::pin(
                        async move { Err(Error::internal(format!("Invalid params: {error}"))) },
                    )
                }
            });
        let kind = Kind::Event { max_tries: None, max_parallel: None };
        Self { definition: JobDefinition::new(P::NAME.to_string(), kind, handler), params: PhantomData }
    }
}

impl<P> EventJob<P> {
    /// Overrides `JobsConfig::max_tries` for this job.
    pub fn max_tries(mut self, max_tries: u32) -> Self {
        if let Kind::Event { max_tries: current, .. } = &mut self.definition.kind {
            *current = Some(max_tries);
        }
        self
    }

    /// Maximum executions of this job running at the same time in this host.
    pub fn max_parallel_executions(mut self, max_parallel: usize) -> Self {
        if let Kind::Event { max_parallel: current, .. } = &mut self.definition.kind {
            *current = Some(max_parallel);
        }
        self
    }

    common_options!(definition);
}

impl<P> From<EventJob<P>> for JobDefinition {
    fn from(job: EventJob<P>) -> Self {
        job.definition
    }
}

/// Jobs scheduled without params (`null`) decode as `{}`, so params structs like
/// `struct Cleanup {}` work wherever the job was scheduled; `{}` also decodes as a unit struct.
fn decode_params<P: DeserializeOwned>(params: Bson) -> std::result::Result<P, bson::de::Error> {
    let fallback = match &params {
        Bson::Null | Bson::Undefined => Some(Bson::Document(Document::new())),
        Bson::Document(document) if document.is_empty() => Some(Bson::Null),
        _ => None,
    };
    from_stored_bson(params).or_else(|error| match fallback {
        Some(fallback) => from_stored_bson(fallback).map_err(|_| error),
        None => Err(error),
    })
}

/// Like `result || null` in dogs.
fn to_bson<R: Serialize>(result: &R) -> Bson {
    to_stored_bson(result).unwrap_or(Bson::Null)
}

/// A value as the driver writes it (not human readable, like `orionrs_mongo::to_bson`): an
/// `orionrs_mongo::date` is a BSON date, as dogs stores a JS `Date`.
#[expect(deprecated, reason = "bson's human_readable option; its replacement wraps each value")]
pub(crate) fn to_stored_bson<T: Serialize + ?Sized>(value: &T) -> bson::ser::Result<Bson> {
    bson::to_bson_with_options(value, SerializerOptions::builder().human_readable(false).build())
}

/// A value as the driver reads it. `orionrs_mongo::date` also reads the ISO strings of the
/// params scheduled by orionrs 5.2.
#[expect(deprecated, reason = "bson's human_readable option; its replacement wraps each value")]
fn from_stored_bson<T: DeserializeOwned>(value: Bson) -> bson::de::Result<T> {
    bson::from_bson_with_options(value, DeserializerOptions::builder().human_readable(false).build())
}

#[cfg(test)]
mod tests {
    use orionrs_mongo::bson::{Bson, Document, doc};
    use serde::Deserialize;

    use super::{Schedule, decode_params};

    #[derive(Deserialize, Debug, PartialEq)]
    struct Empty {}

    #[derive(Deserialize, Debug, PartialEq)]
    struct Unit;

    #[derive(Deserialize, Debug, PartialEq)]
    struct Named {
        name: Option<String>,
    }

    #[test]
    fn decodes_jobs_scheduled_without_params() {
        assert_eq!(decode_params::<Empty>(Bson::Null).unwrap(), Empty {});
        assert_eq!(decode_params::<Named>(Bson::Null).unwrap(), Named { name: None });
        assert_eq!(decode_params::<Unit>(Bson::Null).unwrap(), Unit);
        assert_eq!(decode_params::<Unit>(Bson::Document(Document::new())).unwrap(), Unit);
        let named = decode_params::<Named>(Bson::Document(doc! {"name": "a"})).unwrap();
        assert_eq!(named, Named { name: Some("a".into()) });
        assert!(decode_params::<Named>(Bson::Int32(1)).is_err());
    }

    #[test]
    fn asks_a_custom_schedule_for_the_next_run() {
        let at = orionrs_mongo::bson::DateTime::from_millis(1_767_261_600_000);
        let schedule = Schedule::Custom(std::sync::Arc::new(move || at));
        assert_eq!(schedule.next_run(), at);
    }
}
