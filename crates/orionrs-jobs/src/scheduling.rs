use std::time::Duration;

use orionrs_core::{Result, ResultExt};
use orionrs_mongo::bson::{Bson, DateTime};
use orionrs_mongo::mongodb::Database;
use rand::Rng;
use serde::Serialize;

use crate::definition::{Job, add, to_stored_bson};
use crate::repo::{EventRecord, JobsRepo};

/// When and how an event runs, like the options of `job.schedule()` in dogs.
#[derive(Clone, Debug, Default)]
pub struct ScheduleOptions {
    run_in: Option<Duration>,
    run_at: Option<DateTime>,
    priority: Option<i32>,
    unique_identifier: Option<String>,
}

impl ScheduleOptions {
    pub fn new() -> Self {
        Self::default()
    }

    /// Run after this delay. Takes precedence over `run_at`.
    pub fn run_in(mut self, delay: Duration) -> Self {
        self.run_in = Some(delay);
        self
    }

    pub fn run_at(mut self, date: DateTime) -> Self {
        self.run_at = Some(date);
        self
    }

    /// Higher runs first. Default 100.
    pub fn priority(mut self, priority: i32) -> Self {
        self.priority = Some(priority);
        self
    }

    /// Only one pending event can have this identifier; scheduling another one is skipped.
    pub fn unique_identifier(mut self, unique_identifier: impl Into<String>) -> Self {
        self.unique_identifier = Some(unique_identifier.into());
        self
    }

    fn next_run_at(&self) -> DateTime {
        match (self.run_in, self.run_at) {
            (Some(delay), _) if !delay.is_zero() => add(DateTime::now(), delay),
            (_, Some(date)) => date,
            _ => DateTime::now(),
        }
    }
}

/// What `schedule_many` did, like `ScheduleJobsResult` in dogs.
#[derive(Debug, Default)]
pub struct ScheduleManyResult {
    pub scheduled_count: usize,
    /// Events whose `unique_identifier` already existed.
    pub skipped_count: usize,
    /// The index of the failed event and why.
    pub errors: Vec<(usize, String)>,
}

/// Schedules event jobs, for jobs defined in Rust or in Node. Records are the same as the
/// ones `job.schedule()` writes in JS, so whoever runs the job picks them up.
///
/// ```no_run
/// # async fn run(db: orionrs_mongo::mongodb::Database) -> orionrs_core::Result<()> {
/// use std::time::Duration;
/// use orionrs_jobs::{Job, ScheduleOptions, Scheduler};
///
/// // A job defined in the Orionjs app: Rust only needs its name and params.
/// #[derive(serde::Serialize)]
/// #[serde(rename_all = "camelCase")]
/// struct SendWelcomeEmail { user_id: String }
///
/// impl Job for SendWelcomeEmail {
///     const NAME: &'static str = "sendWelcomeEmail";
/// }
///
/// let scheduler = Scheduler::new(db, 1);
/// let options = ScheduleOptions::new().run_in(Duration::from_secs(10)).unique_identifier("welcome-1");
/// scheduler.schedule(&SendWelcomeEmail { user_id: "1".into() }, options).await?;
/// # Ok(()) }
/// ```
#[derive(Clone)]
pub struct Scheduler {
    repo: JobsRepo,
    n_partitions: u32,
}

impl std::fmt::Debug for Scheduler {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("Scheduler").finish_non_exhaustive()
    }
}

impl Scheduler {
    /// `n_partitions` must be the one the workers use.
    pub fn new(db: Database, n_partitions: u32) -> Self {
        Self::from_repo(JobsRepo::new(db), n_partitions)
    }

    pub(crate) fn from_repo(repo: JobsRepo, n_partitions: u32) -> Self {
        Self { repo, n_partitions: n_partitions.max(1) }
    }

    /// Schedules the job of `params` ([`Job::NAME`]). Returns `false` if an event with the
    /// same `unique_identifier` already exists.
    pub async fn schedule<P: Job + Serialize>(&self, params: &P, options: ScheduleOptions) -> Result<bool> {
        self.schedule_named(P::NAME, params, options).await
    }

    pub(crate) async fn schedule_named(
        &self,
        name: impl Into<String>,
        params: impl Serialize,
        options: ScheduleOptions,
    ) -> Result<bool> {
        let record = self.record(name.into(), to_stored_bson(&params).internal()?, options);
        self.repo.insert_event(record).await
    }

    pub async fn schedule_many<P: Job + Serialize>(
        &self,
        events: impl IntoIterator<Item = (P, ScheduleOptions)>,
    ) -> ScheduleManyResult {
        let mut errors = Vec::new();
        let mut records = Vec::new();
        let mut indexes = Vec::new();
        for (index, (params, options)) in events.into_iter().enumerate() {
            match to_stored_bson(&params) {
                Ok(params) => {
                    indexes.push(index);
                    records.push(self.record(P::NAME.to_string(), params, options));
                }
                Err(error) => errors.push((index, error.to_string())),
            }
        }
        let counts = self.repo.insert_events(records).await;
        errors.extend(counts.errors.into_iter().map(|(index, error)| (indexes[index], error)));
        errors.sort_by_key(|(index, _)| *index);
        ScheduleManyResult {
            scheduled_count: counts.inserted,
            skipped_count: counts.skipped,
            errors,
        }
    }

    /// Moves the pending event of `J` with `unique_identifier` to run at `at`, if `at` is
    /// earlier than its current run date. Pending means not running (unlocked, or its lock
    /// expired) and not `maxTriesReached`. Returns `false` if nothing matched: no event with
    /// this identifier, or it is running, exhausted, or already due by `at`.
    ///
    /// It is one atomic update, so it never races the workers claiming the event.
    pub async fn advance_pending<J: Job>(&self, unique_identifier: &str, at: DateTime) -> Result<bool> {
        self.repo.advance_pending(J::NAME, unique_identifier, at).await
    }

    /// Deletes the pending event of `J` with `unique_identifier`, like `cancelExecution` of
    /// `@orion-js/jobs` v2, but only if it isn't running. Pending means not running (unlocked,
    /// or its lock expired) and not `maxTriesReached`. Returns whether it deleted it: `false` if
    /// there is no such event or it is running or exhausted.
    ///
    /// It is one atomic delete, so it never races the workers claiming the event.
    pub async fn cancel_pending<J: Job>(&self, unique_identifier: &str) -> Result<bool> {
        self.repo.cancel_pending(J::NAME, unique_identifier).await
    }

    /// Deletes the event of `J` with `unique_identifier` if it reached its max tries (status
    /// `maxTriesReached`), so it can be scheduled again. Returns whether it deleted it; pending
    /// and running events are kept.
    pub async fn remove_exhausted<J: Job>(&self, unique_identifier: &str) -> Result<bool> {
        self.repo.remove_exhausted(J::NAME, unique_identifier).await
    }

    fn record(&self, name: String, params: Bson, options: ScheduleOptions) -> EventRecord {
        EventRecord {
            name,
            params,
            next_run_at: options.next_run_at(),
            priority: options.priority.unwrap_or(100),
            unique_identifier: options.unique_identifier,
            partition: rand::rng().random_range(0..self.n_partitions),
        }
    }
}
