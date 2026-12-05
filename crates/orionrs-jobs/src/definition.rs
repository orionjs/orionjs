use std::future::Future;
use std::marker::PhantomData;
use std::pin::Pin;
use std::str::FromStr;
use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;
use chrono_tz::Tz;
use croner::Cron;
use orionrs_core::{Error, Result};
use orionrs_mongo::bson::{self, Bson, DateTime};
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
}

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
        }
    }
}

pub(crate) fn add(date: DateTime, duration: Duration) -> DateTime {
    DateTime::from_millis(date.timestamp_millis() + duration.as_millis() as i64)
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
    pub(crate) save_executions_for: Option<Duration>,
    pub(crate) on_error: Option<ErrorHandler>,
    pub(crate) handler: Handler,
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
        Self { name, kind, lock_time: None, save_executions_for: None, on_error: None, handler }
    }
}

macro_rules! common_options {
    ($($definition:tt)+) => {
        /// Lock for this job instead of `default_lock_time`. Extend it while running with
        /// [`JobContext::extend_lock_time`].
        pub fn lock_time(mut self, lock_time: Duration) -> Self {
            self.$($definition)+.lock_time = Some(lock_time);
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
        let cron = Cron::from_str(expression)?;
        let timezone = Tz::from_str(timezone)
            .map_err(|_| Error::internal(format!("Unknown timezone \"{timezone}\"")))?;
        let schedule = Schedule::Cron { cron: Arc::new(cron), timezone };
        schedule.next_run();
        Ok(Self::new(name.into(), schedule, handler))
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

/// A job that runs once per scheduled event, with typed params, like `createEventJob` in dogs.
/// Clone it to schedule events with [`Scheduler::schedule`](crate::Scheduler::schedule).
///
/// ```
/// use orionrs_jobs::EventJob;
///
/// #[derive(serde::Serialize, serde::Deserialize)]
/// struct SendEmail {
///     to: String,
/// }
///
/// let send_email = EventJob::new("sendEmail", |params: SendEmail, context| async move {
///     println!("Sending to {} (try {})", params.to, context.tries());
///     Ok(())
/// })
/// .max_tries(5);
/// ```
pub struct EventJob<P> {
    definition: JobDefinition,
    params: PhantomData<fn(P) -> P>,
}

impl<P> Clone for EventJob<P> {
    fn clone(&self) -> Self {
        Self { definition: self.definition.clone(), params: PhantomData }
    }
}

impl<P: DeserializeOwned + 'static> EventJob<P> {
    pub fn new<F, Fut, R>(name: impl Into<String>, handler: F) -> Self
    where
        F: Fn(P, JobContext) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<R>> + Send + 'static,
        R: Serialize,
    {
        let handler: Handler =
            Arc::new(move |params, context| match bson::from_bson::<P>(params) {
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
        Self { definition: JobDefinition::new(name.into(), kind, handler), params: PhantomData }
    }
}

impl<P> EventJob<P> {
    pub fn name(&self) -> &str {
        &self.definition.name
    }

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

impl<P> From<&EventJob<P>> for JobDefinition {
    fn from(job: &EventJob<P>) -> Self {
        job.definition.clone()
    }
}

/// Like `result || null` in dogs.
fn to_bson<R: Serialize>(result: &R) -> Bson {
    bson::to_bson(result).unwrap_or(Bson::Null)
}
