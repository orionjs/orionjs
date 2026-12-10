use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use orionrs_core::Result;
use orionrs_mongo::bson::Bson;
use tokio::sync::{Mutex, watch};
use tokio::time::Instant;

use crate::record::JobToRun;
use crate::repo::JobsRepo;

/// The lock as the running execution sees it: when it expires, or that it was lost.
#[derive(Clone, Copy, Debug)]
pub(crate) struct LockState {
    pub deadline: Instant,
    pub lost: bool,
}

/// What a running job knows about itself, like the `ExecutionContext` of dogs.
#[derive(Clone)]
pub struct JobContext {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for JobContext {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("JobContext").finish_non_exhaustive()
    }
}

struct Inner {
    record: JobToRun,
    repo: JobsRepo,
    lock: watch::Sender<LockState>,
    finished: AtomicBool,
    extending: Mutex<()>,
    /// `true` once the scheduler is stopping.
    stop: watch::Receiver<bool>,
}

impl JobContext {
    pub(crate) fn new(record: JobToRun, repo: JobsRepo, deadline: Instant, stop: watch::Receiver<bool>) -> Self {
        let lock = LockState { deadline, lost: false };
        let inner = Inner {
            record,
            repo,
            lock: watch::channel(lock).0,
            finished: AtomicBool::new(false),
            extending: Mutex::new(()),
            stop,
        };
        Self { inner: Arc::new(inner) }
    }

    pub fn record(&self) -> &JobToRun {
        &self.inner.record
    }

    /// Tries including this one.
    pub fn tries(&self) -> u32 {
        self.inner.record.tries
    }

    pub fn params(&self) -> Option<&Bson> {
        self.inner.record.params.as_ref()
    }

    /// The lock expired or another execution took the job: this execution can't change the
    /// job anymore and its result will be ignored.
    pub fn is_stale(&self) -> bool {
        self.inner.lock.borrow().lost
    }

    /// Resolves once this execution becomes stale (right away if it is), like `onStale` in
    /// dogs: `select!` on it to clean up or stop. A job that doesn't renew its lock keeps
    /// running after it, detached, and its result is ignored.
    pub async fn stale(&self) {
        let mut lock = self.inner.lock.subscribe();
        let _ = lock.wait_for(|lock| lock.lost).await;
    }

    /// Locks the job for `duration` from now. Call it periodically in long jobs so they don't
    /// become stale. Does nothing once the execution finished or became stale.
    pub async fn extend_lock_time(&self, duration: Duration) -> Result<()> {
        let _extending = self.inner.extending.lock().await;
        if self.is_inactive() {
            tracing::warn!(
                execution_id = self.inner.record.execution_id,
                "Will not extend the lock of a stale or finished execution"
            );
            return Ok(());
        }

        let record = &self.inner.record;
        let deadline = Instant::now() + duration;
        match self.inner.repo.update_lock_time(&record.job_id, &record.lock_id, duration).await {
            Ok(true) => {
                if !self.is_inactive() {
                    self.inner.lock.send_modify(|lock| lock.deadline = deadline);
                }
                Ok(())
            }
            Ok(false) => {
                self.mark_lost();
                Ok(())
            }
            Err(error) => {
                self.mark_lost();
                Err(error)
            }
        }
    }

    /// Renews the lock for `lock_time` every third of it, and returns once the lock is lost. An
    /// error doesn't lose it: the lock expires unless a later renewal works. Dropped when the
    /// execution finishes.
    pub(crate) async fn keep_lock(&self, lock_time: Duration) {
        let period = (lock_time / 3).max(Duration::from_millis(1));
        loop {
            tokio::time::sleep(period).await;
            let _extending = self.inner.extending.lock().await;
            if self.is_inactive() {
                return;
            }
            let record = &self.inner.record;
            let deadline = Instant::now() + lock_time;
            match self.inner.repo.update_lock_time(&record.job_id, &record.lock_id, lock_time).await {
                Ok(true) => self.inner.lock.send_modify(|lock| lock.deadline = deadline),
                Ok(false) => {
                    self.mark_lost();
                    return;
                }
                Err(error) => tracing::warn!(%error, "Error renewing the lock of job \"{}\", retrying", record.name),
            }
        }
    }

    /// Whether the app is shutting down. [`crate::JobsHandle::stop`] waits for the running
    /// executions, so a job that runs for long (a loop that renews its lock) should end.
    pub fn is_stopping(&self) -> bool {
        *self.inner.stop.borrow()
    }

    /// Resolves once the app starts shutting down, to `select!` on in a job that would
    /// otherwise run until its work is done.
    pub async fn stopping(&self) {
        let mut stop = self.inner.stop.clone();
        let _ = stop.wait_for(|stopping| *stopping).await;
    }

    fn is_inactive(&self) -> bool {
        self.inner.finished.load(Ordering::SeqCst) || self.is_stale()
    }

    pub(crate) fn subscribe_lock(&self) -> watch::Receiver<LockState> {
        self.inner.lock.subscribe()
    }

    pub(crate) fn mark_lost(&self) {
        self.inner.lock.send_modify(|lock| lock.lost = true);
    }

    pub(crate) fn mark_finished(&self) {
        self.inner.finished.store(true, Ordering::SeqCst);
    }
}
