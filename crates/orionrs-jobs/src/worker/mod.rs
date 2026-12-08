//! The scheduler: one claim loop with two capacity pools (Rust jobs and jobs dispatched to
//! Node), the adaptive acquisition hint probe and the partition reconciler, like
//! `WorkerService` in dogs.

mod claim_loop;
mod probe;
mod reconciler;

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard};

use orionrs_core::node::NodeClient;
use orionrs_mongo::mongodb::Database;
use rand::seq::SliceRandom;
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tokio::time::Instant;

use crate::config::JobsConfig;
use crate::definition::{BoxFuture, JobDefinition};
use crate::record::JobToRun;
use crate::node::{self, NodeHost, NodeJobs};
use crate::repo::{AcquisitionHint, JobsRepo};
use crate::scheduling::Scheduler;

/// The jobs of this host. Add Rust jobs, then [`start`](Jobs::start) it.
///
/// ```no_run
/// # async fn run(db: orionrs_mongo::mongodb::Database, node: Option<orionrs_core::node::NodeClient>) -> orionrs_core::Result<()> {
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
/// let handle = jobs.start(node);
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
    elsewhere: HashSet<String>,
}

pub(crate) type MaxTriesHandler = Arc<dyn Fn(JobToRun) -> BoxFuture<orionrs_core::Result<()>> + Send + Sync>;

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
            elsewhere: HashSet::new(),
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

    /// Adds a Rust job. A job with the same name in Node is not dispatched to Node anymore.
    pub fn job(mut self, job: impl Into<JobDefinition>) -> Self {
        let job = job.into();
        if self.definitions.contains_key(&job.name) {
            tracing::warn!("Job \"{}\" was added twice; keeping the last one", job.name);
        }
        self.definitions.insert(job.name.clone(), job);
        self
    }

    /// Runs after an event job of Rust is marked `maxTriesReached`, to tell someone
    /// (`onMaxTriesReached` in dogs). It runs only if the mark was written, and the job keeps
    /// its slot until it ends. An error is logged and the job stays marked. Jobs that run in
    /// Node use the app's own `onMaxTriesReached`.
    pub fn on_max_tries_reached<F, Fut>(mut self, handler: F) -> Self
    where
        F: Fn(JobToRun) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = orionrs_core::Result<()>> + Send + 'static,
    {
        self.on_max_tries_reached = Some(Arc::new(move |job| Box::pin(handler(job))));
        self
    }

    pub fn scheduler(&self) -> Scheduler {
        Scheduler::from_repo(self.repo.clone(), self.config.n_partitions)
    }

    /// The names of its Rust jobs.
    pub fn job_names(&self) -> Vec<String> {
        self.definitions.keys().cloned().collect()
    }

    /// Jobs that another `Jobs` of this host runs in Rust (a separate pool): with a Node
    /// worker, their Orionjs versions aren't run in Node either. `App` sets it when it has
    /// several `Jobs`.
    pub fn runs_elsewhere(mut self, names: impl IntoIterator<Item = String>) -> Self {
        self.elsewhere.extend(names);
        self
    }

    /// Starts claiming jobs: the Rust ones, and with `node`, the ones the app registered in
    /// its `jobs` manifest that Rust doesn't define. Must run inside a tokio runtime.
    pub fn start(self, node: Option<NodeClient>) -> JobsHandle {
        self.start_with(node.map(|node| Arc::new(node) as Arc<dyn NodeHost>))
    }

    pub(crate) fn start_with(self, node: Option<Arc<dyn NodeHost>>) -> JobsHandle {
        let shared = Arc::new(Shared {
            state: Mutex::new(State::new(self.config.n_partitions)),
            repo: self.repo,
            config: self.config,
            rust_jobs: self.definitions,
            on_max_tries_reached: self.on_max_tries_reached,
            elsewhere: self.elsewhere,
            node,
            capacity: watch::channel(0).0,
            changes: watch::channel(0).0,
            stop: watch::channel(false).0,
        });
        let mut tasks = Vec::new();
        if let Some(node) = &shared.node {
            tasks.push(tokio::spawn(node::watch_manifest(shared.clone(), node.manifest())));
        }
        tasks.push(tokio::spawn(probe::run(shared.clone())));
        tasks.push(tokio::spawn(reconciler::run(shared.clone())));
        tasks.push(tokio::spawn(claim_loop::run(shared.clone())));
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

    /// Executions (Rust and Node) using capacity right now.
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pool {
    Rust,
    Node,
}

pub(crate) struct Shared {
    pub repo: JobsRepo,
    pub config: JobsConfig,
    pub rust_jobs: HashMap<String, JobDefinition>,
    pub on_max_tries_reached: Option<MaxTriesHandler>,
    /// Rust jobs of another `Jobs` of the host, not run in Node.
    pub elsewhere: HashSet<String>,
    pub node: Option<Arc<dyn NodeHost>>,
    state: Mutex<State>,
    /// Bumped whenever an execution releases its capacity.
    capacity: watch::Sender<u64>,
    /// Bumped whenever the Node jobs change.
    pub changes: watch::Sender<u64>,
    stop: watch::Sender<bool>,
}

pub(crate) struct State {
    rust_running: usize,
    node_running: usize,
    running_by_name: HashMap<String, usize>,
    pub node_jobs: Option<Arc<NodeJobs>>,
    pub node_paused_until: Option<Instant>,
    /// Consecutive failures to reach Node, for the pause backoff.
    pub node_failures: u32,
    pub hint: AcquisitionHint,
    partition_order: Vec<u32>,
    partition_cursor: usize,
}

impl State {
    fn new(n_partitions: u32) -> Self {
        Self {
            rust_running: 0,
            node_running: 0,
            running_by_name: HashMap::new(),
            node_jobs: None,
            node_paused_until: None,
            node_failures: 0,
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
        let state = self.state();
        state.rust_running + state.node_running
    }

    /// Rust job names, then the Node ones.
    pub(crate) fn all_job_names(&self) -> Vec<String> {
        let mut names: Vec<String> = self.rust_jobs.keys().cloned().collect();
        if let Some(node_jobs) = &self.state().node_jobs {
            names.extend(node_jobs.names.iter().cloned());
        }
        names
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

    pub(crate) fn reserve(self: &Arc<Self>, pool: Pool, name: &str) -> CapacityGuard {
        let mut state = self.state();
        match pool {
            Pool::Rust => state.rust_running += 1,
            Pool::Node => state.node_running += 1,
        }
        *state.running_by_name.entry(name.to_string()).or_default() += 1;
        CapacityGuard { shared: self.clone(), pool, name: name.to_string() }
    }

    fn release(&self, pool: Pool, name: &str) {
        let mut state = self.state();
        match pool {
            Pool::Rust => state.rust_running -= 1,
            Pool::Node => state.node_running -= 1,
        }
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
    pool: Pool,
    name: String,
}

impl Drop for CapacityGuard {
    fn drop(&mut self) {
        self.shared.release(self.pool, &self.name);
    }
}
