//! Runs a claimed Rust job like `Executor.executeJob` in dogs: max tries, per-job lock time,
//! stale detection, and the success or error writes, all fenced by `lockId`.

use std::sync::Arc;
use std::time::Duration;

use orionrs_core::{Error, Result};
use orionrs_mongo::bson::{Bson, DateTime};
use tokio::task::JoinHandle;
use tokio::time::Instant;

use crate::context::JobContext;
use crate::definition::{JobDefinition, Kind, OnError, add};
use crate::record::JobToRun;
use crate::repo::HistoryEntry;
use crate::worker::{CapacityGuard, Shared};

const DEFAULT_SAVE_EXECUTIONS_FOR: Duration = Duration::from_secs(60 * 60 * 24 * 7);

enum Outcome {
    Finished(Result<Bson>),
    Stale,
}

struct Execution<'a> {
    shared: &'a Shared,
    job: &'a JobDefinition,
    record: JobToRun,
    started_at: DateTime,
}

pub(crate) async fn execute(
    shared: Arc<Shared>,
    job: JobDefinition,
    record: JobToRun,
    guard: CapacityGuard,
) {
    if record.job_type != job.job_type() {
        tracing::warn!(
            "Job record \"{}\" is \"{}\" but definition is \"{}\"",
            record.name,
            record.job_type.as_str(),
            job.job_type().as_str()
        );
        return;
    }
    let max_tries = match job.kind {
        Kind::Event { max_tries, .. } => max_tries.or(shared.config.max_tries),
        Kind::Recurrent { .. } => None,
    };
    if max_tries.is_some_and(|max_tries| record.tries > max_tries) {
        handle_max_tries_reached(&shared, &record).await;
        return;
    }

    let lock_time = job.lock_time.unwrap_or(record.lock_time);
    // Taken before the write, so the execution's deadline is never after the stored lock.
    let deadline = Instant::now() + lock_time;
    if lock_time != record.lock_time {
        match shared.repo.update_lock_time(&record.job_id, &record.lock_id, lock_time).await {
            Ok(true) => {}
            Ok(false) => {
                tracing::warn!(
                    "Will not execute job \"{}\" because its lock is no longer owned",
                    record.name
                );
                return;
            }
            Err(error) => {
                tracing::error!(%error, "Error updating the lock of job \"{}\"", record.name);
                return;
            }
        }
    }

    let context = JobContext::new(record.clone(), shared.repo.clone(), deadline, shared.subscribe_stop());
    let execution = Execution { shared: &shared, job: &job, record, started_at: DateTime::now() };
    let params = execution.record.params.clone().unwrap_or(Bson::Null);
    let run = match &shared.around {
        Some(around) => {
            let handler = job.handler.clone();
            let handler_context = context.clone();
            let inner = Box::pin(async move { handler(params, handler_context).await });
            around(&execution.record.name, inner)
        }
        None => (job.handler)(params, context.clone()),
    };
    let task = tokio::spawn(run);
    let handler = task.abort_handle();
    let renew_lock_time = job.renew_lock.then_some(lock_time);
    match watch_task(&context, task, renew_lock_time).await {
        Outcome::Stale => {
            // A job that renews its lock is cancelled once it loses it. Others keep running
            // detached; their result is ignored.
            if job.renew_lock {
                handler.abort();
            }
            execution.mark_stale(Some(guard)).await;
        }
        Outcome::Finished(Ok(result)) => execution.after_success(result).await,
        Outcome::Finished(Err(error)) => execution.after_error(error, &context).await,
    }
}

/// Waits for the handler while the lock lasts, renewing it for `renew_lock_time` if given.
async fn watch_task(
    context: &JobContext,
    mut task: JoinHandle<Result<Bson>>,
    renew_lock_time: Option<Duration>,
) -> Outcome {
    let mut lock = context.subscribe_lock();
    let renewals = async {
        match renew_lock_time {
            Some(lock_time) => context.keep_lock(lock_time).await,
            None => std::future::pending().await,
        }
    };
    tokio::pin!(renewals);
    loop {
        let current = *lock.borrow_and_update();
        if current.lost {
            return Outcome::Stale;
        }
        tokio::select! {
            biased;
            result = &mut task => {
                // Like dogs, a result that comes after the lock was lost is ignored: the
                // execution is stale even if both happened at once.
                if context.is_stale() {
                    return Outcome::Stale;
                }
                context.mark_finished();
                let result = result.unwrap_or_else(|error| Err(Error::internal(format!("Job panicked: {error}"))));
                return Outcome::Finished(result);
            }
            () = tokio::time::sleep_until(current.deadline) => {
                context.mark_lost();
                return Outcome::Stale;
            }
            _ = lock.changed() => {}
            // Renewals only end once the lock is lost.
            () = &mut renewals => return Outcome::Stale,
        }
    }
}

async fn handle_max_tries_reached(shared: &Shared, record: &JobToRun) {
    tracing::warn!(
        "Job \"{}\" has exceeded max tries ({}). Marking as maxTriesReached.",
        record.name,
        record.tries
    );
    let retention = shared.config.max_tries_reached_retention;
    match shared.repo.mark_max_tries_reached(record, retention).await {
        Ok(true) => {
            let Some(on_max_tries_reached) = &shared.on_max_tries_reached else { return };
            if let Err(error) = on_max_tries_reached(record.clone()).await {
                tracing::error!(%error, "Error in onMaxTriesReached callback for job \"{}\"", record.name);
            }
        }
        Ok(false) => tracing::warn!(
            "Could not mark job \"{}\" because its lock is no longer owned",
            record.name
        ),
        Err(error) => {
            tracing::error!(%error, "Error marking job \"{}\" as maxTriesReached", record.name);
        }
    }
}

impl Execution<'_> {
    async fn after_success(&self, result: Bson) {
        let owns = match &self.job.kind {
            Kind::Recurrent { schedule, priority } => {
                self.shared
                    .repo
                    .schedule_next_run(&self.record, schedule.next_run(), true, *priority)
                    .await
            }
            Kind::Event { .. } => self.shared.repo.delete_event_job(&self.record).await,
        };
        self.finish(owns, "success", None, result).await;
    }

    async fn after_error(&self, error: Error, context: &JobContext) {
        let retry_at = match &self.job.on_error {
            None => {
                tracing::error!(%error, "Error executing job \"{}\"", self.record.name);
                None
            }
            Some(on_error) => {
                tracing::info!(%error, "Error executing job \"{}\"", self.record.name);
                match on_error(&error, context) {
                    OnError::Retry(delay) => Some(add(DateTime::now(), delay)),
                    OnError::RetryAt(date) => Some(date),
                    OnError::Dismiss => None,
                }
            }
        };
        let repo = &self.shared.repo;
        let owns = match (retry_at, &self.job.kind) {
            (Some(retry_at), Kind::Recurrent { priority, .. }) => {
                repo.schedule_next_run(&self.record, retry_at, false, *priority).await
            }
            (Some(retry_at), Kind::Event { .. }) => {
                repo.schedule_next_run(&self.record, retry_at, false, self.record.priority).await
            }
            (None, Kind::Recurrent { schedule, priority }) => {
                repo.schedule_next_run(&self.record, schedule.next_run(), true, *priority).await
            }
            // Like dogs: the event stays locked and runs again when the lock expires.
            (None, Kind::Event { .. }) => Ok(true),
        };
        self.finish(owns, "error", Some(error.to_string()), Bson::Null).await;
    }

    async fn finish(
        &self,
        owns: Result<bool>,
        status: &'static str,
        error_message: Option<String>,
        result: Bson,
    ) {
        match owns {
            Ok(true) => self.save_execution(status, error_message, result).await,
            Ok(false) => self.mark_stale(None).await,
            Err(error) => {
                tracing::error!(%error, "Unhandled error executing job \"{}\"", self.record.name);
            }
        }
    }

    /// Lowers the priority so other jobs go first, frees the capacity and records the stale
    /// execution. The job runs again once its lock expires.
    async fn mark_stale(&self, guard: Option<CapacityGuard>) {
        let record = &self.record;
        tracing::warn!("Job \"{}\" is stale", record.name);
        if let Err(error) = self.shared.repo.set_priority(&record.job_id, &record.lock_id, 0).await
        {
            tracing::error!(%error, "Error lowering priority for stale job \"{}\"", record.name);
        }
        drop(guard);
        self.save_execution("stale", None, Bson::Null).await;
    }

    async fn save_execution(
        &self,
        status: &'static str,
        error_message: Option<String>,
        result: Bson,
    ) {
        let keep_for = self.job.save_executions_for.unwrap_or(DEFAULT_SAVE_EXECUTIONS_FOR);
        if keep_for.is_zero() {
            return;
        }
        let entry = HistoryEntry {
            job: &self.record,
            started_at: self.started_at,
            status,
            error_message,
            result,
            keep_for,
        };
        if let Err(error) = self.shared.repo.save_execution(entry).await {
            tracing::error!(%error, "Error saving the execution of job \"{}\"", self.record.name);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use orionrs_mongo::bson::{Document, doc};

    use crate::test_support::{find_one, test_db, wait_until};
    use crate::{EventJob, Job, Jobs, JobsConfig, ScheduleOptions};

    #[derive(serde::Serialize, serde::Deserialize)]
    struct LosesItsLock {}

    impl Job for LosesItsLock {
        const NAME: &'static str = "losesItsLock";
    }

    /// The lock is lost right before the handler returns: like dogs, the late success is
    /// ignored and the event job stays, instead of being deleted as done.
    #[tokio::test]
    async fn ignores_a_result_that_comes_after_the_lock_was_lost() {
        let db = test_db("late_result").await;
        let job = EventJob::new(|_: LosesItsLock, context| async move {
            context.mark_lost();
            Ok(())
        });
        let config = JobsConfig { poll_interval: Duration::from_millis(20), ..Default::default() };
        let jobs = Jobs::new(db.clone()).with_config(config).job(job);
        let scheduler = jobs.scheduler();
        let handle = jobs.start();
        scheduler.schedule(&LosesItsLock {}, ScheduleOptions::new()).await.unwrap();
        let history = db.collection::<Document>(crate::repo::HISTORY_COLLECTION);
        wait_until(async || history.count_documents(doc! {"jobName": "losesItsLock"}).await.unwrap() > 0).await;
        handle.stop().await;

        let execution = history.find_one(doc! {"jobName": "losesItsLock"}).await.unwrap().unwrap();
        assert_eq!(execution.get_str("status").unwrap(), "stale");
        assert!(find_one(&db, doc! {"jobName": "losesItsLock"}).await.is_some());
        db.drop().await.unwrap();
    }

    #[derive(serde::Serialize, serde::Deserialize)]
    struct RunsForever {}

    impl Job for RunsForever {
        const NAME: &'static str = "runsForever";
    }

    /// A job that would run forever ends when the host stops, so `stop` doesn't hang.
    #[tokio::test]
    async fn tells_running_jobs_the_host_is_stopping() {
        let db = test_db("stopping").await;
        let started = std::sync::Arc::new(tokio::sync::Notify::new());
        let running = started.clone();
        let job = EventJob::new(move |_: RunsForever, context| {
            let running = running.clone();
            async move {
                assert!(!context.is_stopping());
                running.notify_one();
                context.stopping().await;
                assert!(context.is_stopping());
                Ok(())
            }
        });
        let config = JobsConfig { poll_interval: Duration::from_millis(20), ..Default::default() };
        let jobs = Jobs::new(db.clone()).with_config(config).job(job);
        let scheduler = jobs.scheduler();
        let handle = jobs.start();
        scheduler.schedule(&RunsForever {}, ScheduleOptions::new()).await.unwrap();
        started.notified().await;
        tokio::time::timeout(Duration::from_secs(5), handle.stop()).await.unwrap();
        db.drop().await.unwrap();
    }
}
