//! The scheduler: the claim loop, the adaptive acquisition hint probe and the partition
//! reconciler, like `WorkerService` in dogs.

mod claim_loop;
mod probe;
mod reconciler;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

use orionrs_mongo::bson::Bson;
use orionrs_mongo::mongodb::Database;
use rand::seq::SliceRandom;
use tokio::sync::watch;
use tokio::task::JoinHandle;

use crate::config::JobsConfig;
use crate::definition::{BoxFuture, JobDefinition};
use crate::record::JobToRun;
use crate::repo::{AcquisitionHint, JobsRepo};
use crate::scheduling::Scheduler;

/// The jobs of this host. Add Rust jobs, then [`start`](Jobs::start) it.
///
/// ```no_run
/// # async fn run(db: orionrs_mongo::mongodb::Database) -> orionrs_core::Result<()> {
/// use std::time::Duration;
/// use orionrs_jobs::{EventJob, Job, Jobs, JobsConfig, RecurrentJob, ScheduleOptions};
///
/// #[derive(serde::Serialize, serde::Deserialize)]
/// struct SendEmail { to: String }
///
/// impl Job for SendEmail {
///     const NAME: &'static str = "sendEmail";
/// }
///
/// let send_email = EventJob::new(|params: SendEmail, _context| async move {
///     println!("Sending to {}", params.to);
///     Ok(())
/// });
/// let jobs = Jobs::new(db)
///     .with_config(JobsConfig { workers_count: 8, ..Default::default() })
///     .job(RecurrentJob::every("cleanup", Duration::from_secs(60), |_context| async { Ok(()) }))
///     .job(send_email);
/// let scheduler = jobs.scheduler();
/// let handle = jobs.start();
///
/// scheduler.schedule(&SendEmail { to: "a@b.c".into() }, ScheduleOptions::new()).await?;
/// handle.stop().await;
/// # Ok(()) }
/// ```
pub struct Jobs {
    repo: JobsRepo,
    config: JobsConfig,
    definitions: HashMap<String, JobDefinition>,
    on_max_tries_reached: Option<MaxTriesHandler>,
    around: Option<AroundHandler>,
}

pub(crate) type MaxTriesHandler = Arc<dyn Fn(JobToRun) -> BoxFuture<orionrs_core::Result<()>> + Send + Sync>;
pub(crate) type AroundHandler =
    Arc<dyn Fn(&str, BoxFuture<orionrs_core::Result<Bson>>) -> BoxFuture<orionrs_core::Result<Bson>> + Send + Sync>;

impl std::fmt::Debug for Jobs {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Jobs")
            .field("config", &self.config)
            .field("definitions", &self.definitions.keys())
            .finish_non_exhaustive()
    }
}

impl Jobs {
    pub fn new(db: Database) -> Self {
        Self {
            repo: JobsRepo::new(db),
            config: JobsConfig::default(),
            definitions: HashMap::new(),
            on_max_tries_reached: None,
            around: None,
        }
    }

    /// Replaces the default [`JobsConfig`].
    ///
    /// # Panics
    ///
    /// If `config.n_partitions` is 0.
    pub fn with_config(mut self, config: JobsConfig) -> Self {
        assert!(config.n_partitions > 0, "n_partitions must be a positive integer");
        self.config = config;
        self
    }

    /// Adds a job.
    pub fn job(mut self, job: impl Into<JobDefinition>) -> Self {
        let job = job.into();
        if self.definitions.contains_key(&job.name) {
            tracing::warn!("Job \"{}\" was added twice; keeping the last one", job.name);
        }
        self.definitions.insert(job.name.clone(), job);
        self
    }

    /// Runs after an event job is marked `maxTriesReached`, to tell someone
    /// (`onMaxTriesReached` in dogs). It runs only if the mark was written, and the job keeps
    /// its slot until it ends. An error is logged and the job stays marked.
    pub fn on_max_tries_reached<F, Fut>(mut self, handler: F) -> Self
    where
        F: Fn(JobToRun) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = orionrs_core::Result<()>> + Send + 'static,
    {
        self.on_max_tries_reached = Some(Arc::new(move |job| Box::pin(handler(job))));
        self
    }

    /// Runs around every execution of every job (recurrent and event), in the same tokio task
    /// that polls the handler. `wrap(name, execution)` must poll and return `execution`.
    /// Calling `around` more than once composes wrappers so the latest added runs outermost.
    pub fn around<F>(mut self, wrap: F) -> Self
    where
        F: Fn(&str, BoxFuture<orionrs_core::Result<Bson>>) -> BoxFuture<orionrs_core::Result<Bson>>
            + Send
            + Sync
            + 'static,
    {
        self.around = Some(match self.around {
            Some(inner) => Arc::new(move |name, run| wrap(name, inner(name, run))),
            None => Arc::new(wrap),
        });
        self
    }

    pub fn scheduler(&self) -> Scheduler {
        Scheduler::from_repo(self.repo.clone(), self.config.n_partitions)
    }

    /// The names of its jobs.
    pub fn job_names(&self) -> Vec<String> {
        self.definitions.keys().cloned().collect()
    }

    /// Starts claiming its jobs. Must run inside a tokio runtime.
    pub fn start(self) -> JobsHandle {
        let shared = Arc::new(Shared {
            state: Mutex::new(State::new(self.config.n_partitions)),
            repo: self.repo,
            config: self.config,
            jobs: self.definitions,
            on_max_tries_reached: self.on_max_tries_reached,
            around: self.around,
            capacity: watch::channel(0).0,
            stop: watch::channel(false).0,
        });
        let tasks = vec![
            tokio::spawn(probe::run(shared.clone())),
            tokio::spawn(reconciler::run(shared.clone())),
            tokio::spawn(claim_loop::run(shared.clone())),
        ];
        JobsHandle { shared, tasks }
    }
}

/// The running scheduler. Dropping it stops claiming without waiting.
pub struct JobsHandle {
    shared: Arc<Shared>,
    tasks: Vec<JoinHandle<()>>,
}

impl std::fmt::Debug for JobsHandle {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("JobsHandle").finish_non_exhaustive()
    }
}

impl JobsHandle {
    pub fn scheduler(&self) -> Scheduler {
        Scheduler::from_repo(self.shared.repo.clone(), self.shared.config.n_partitions)
    }

    /// Executions using capacity right now.
    pub fn running_executions(&self) -> usize {
        self.shared.active()
    }

    /// Stops claiming and waits for the running executions to finish or become stale.
    pub async fn stop(mut self) {
        tracing::info!("Stopping job scheduler...");
        self.shared.stop.send_replace(true);
        for task in std::mem::take(&mut self.tasks) {
            let _ = task.await;
        }
        let mut capacity = self.shared.capacity.subscribe();
        while self.shared.active() > 0 {
            if capacity.changed().await.is_err() {
                return;
            }
        }
    }
}

impl Drop for JobsHandle {
    fn drop(&mut self) {
        self.shared.stop.send_replace(true);
    }
}

pub(crate) struct Shared {
    pub repo: JobsRepo,
    pub config: JobsConfig,
    pub jobs: HashMap<String, JobDefinition>,
    pub on_max_tries_reached: Option<MaxTriesHandler>,
    pub around: Option<AroundHandler>,
    state: Mutex<State>,
    /// Bumped whenever an execution releases its capacity.
    capacity: watch::Sender<u64>,
    stop: watch::Sender<bool>,
}

pub(crate) struct State {
    running: usize,
    running_by_name: HashMap<String, usize>,
    pub hint: AcquisitionHint,
    partition_order: Vec<u32>,
    partition_cursor: usize,
}

impl State {
    fn new(n_partitions: u32) -> Self {
        Self {
            running: 0,
            running_by_name: HashMap::new(),
            hint: AcquisitionHint::ByJobName,
            partition_order: shuffled_partitions(n_partitions),
            partition_cursor: 0,
        }
    }

    fn running_of(&self, name: &str) -> usize {
        self.running_by_name.get(name).copied().unwrap_or(0)
    }
}

fn shuffled_partitions(n_partitions: u32) -> Vec<u32> {
    let mut partitions: Vec<u32> = (0..n_partitions).collect();
    partitions.shuffle(&mut rand::rng());
    partitions
}

impl Shared {
    pub(crate) fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(crate) fn is_stopped(&self) -> bool {
        *self.stop.borrow()
    }

    pub(crate) fn subscribe_stop(&self) -> watch::Receiver<bool> {
        self.stop.subscribe()
    }

    pub(crate) async fn stopped(&self) {
        let _ = self.stop.subscribe().wait_for(|stopped| *stopped).await;
    }

    pub(crate) fn active(&self) -> usize {
        self.state().running
    }

    pub(crate) fn job_names(&self) -> Vec<String> {
        self.jobs.keys().cloned().collect()
    }

    /// Every claim checks the next partition; the order is reshuffled after each sweep.
    pub(crate) fn next_partition(&self) -> u32 {
        let mut state = self.state();
        let partition = state.partition_order[state.partition_cursor];
        state.partition_cursor += 1;
        if state.partition_cursor >= state.partition_order.len() {
            state.partition_order = shuffled_partitions(self.config.n_partitions);
            state.partition_cursor = 0;
        }
        partition
    }

    pub(crate) fn reserve(self: &Arc<Self>, name: &str) -> CapacityGuard {
        let mut state = self.state();
        state.running += 1;
        *state.running_by_name.entry(name.to_string()).or_default() += 1;
        CapacityGuard { shared: self.clone(), name: name.to_string() }
    }

    fn release(&self, name: &str) {
        let mut state = self.state();
        state.running -= 1;
        if let Some(count) = state.running_by_name.get_mut(name) {
            *count -= 1;
            if *count == 0 {
                state.running_by_name.remove(name);
            }
        }
        drop(state);
        self.capacity.send_modify(|version| *version += 1);
    }
}

/// Capacity used by one execution, released when dropped.
pub(crate) struct CapacityGuard {
    shared: Arc<Shared>,
    name: String,
}

impl Drop for CapacityGuard {
    fn drop(&mut self) {
        self.shared.release(&self.name);
    }
}
