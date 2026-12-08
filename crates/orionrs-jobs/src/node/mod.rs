//! Jobs still written in JavaScript. Rust claims them and Node runs them with its own
//! `Executor` through the `jobs` host service (`jobs.execute`, `jobs.filter`).

mod dispatch;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::time::Duration;

use orionrs_core::node::{Manifest, NodeClient, NodeError};
use serde::Deserialize;
use serde_json::Value;
use tokio::sync::watch;
use tokio::time::Instant;

use crate::definition::{BoxFuture, JobDefinition};
use crate::record::JobType;
use crate::worker::Shared;

pub(crate) use dispatch::{dispatch, filter};

/// After Node fails to answer, its jobs are not claimed until it restarts or this passes,
/// doubling on each consecutive failure up to `MAX_NODE_PAUSE`.
const NODE_PAUSE: Duration = Duration::from_secs(5);
const MAX_NODE_PAUSE: Duration = Duration::from_secs(60);

/// What the jobs need from the Orionjs app. A trait so tests can fake Node.
pub(crate) trait NodeHost: Send + Sync + 'static {
    fn manifest(&self) -> watch::Receiver<Option<Arc<Manifest>>>;
    fn call(&self, action: &'static str, body: Value) -> BoxFuture<Result<Value, NodeError>>;
}

impl NodeHost for NodeClient {
    fn manifest(&self) -> watch::Receiver<Option<Arc<Manifest>>> {
        NodeClient::manifest(self)
    }

    fn call(&self, action: &'static str, body: Value) -> BoxFuture<Result<Value, NodeError>> {
        let client = self.clone();
        Box::pin(async move { client.call::<Value>(action, &body).await })
    }
}

/// The `jobs` service of the manifest, registered by `startWorkers` in host mode.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct JobsManifest {
    config: ManifestConfig,
    #[serde(default)]
    jobs: BTreeMap<String, ManifestJob>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ManifestConfig {
    n_partitions: Option<u32>,
    #[serde(default)]
    has_jobs_filter: bool,
    /// `workersCount` of each `startWorkers` call, by group index.
    workers_groups: Vec<usize>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ManifestJob {
    #[serde(rename = "type")]
    job_type: JobType,
    max_parallel_executions_per_server: Option<usize>,
    #[serde(default)]
    has_can_take_jobs: bool,
    /// The `startWorkers` call that registered it.
    workers_group: usize,
}

/// The Node jobs Rust claims: the manifest's jobs minus the ones Rust defines.
#[derive(Debug)]
pub(crate) struct NodeJobs {
    pub instance_id: String,
    pub names: Vec<String>,
    /// Node has `getJobsFilter` or a `canTakeJobs`: ask it before claiming its jobs.
    pub needs_filter: bool,
    max_parallel: HashMap<String, usize>,
    /// Capacity of each `startWorkers` call, so their jobs don't use each other's workers.
    workers_groups: Vec<usize>,
    group_of: HashMap<String, usize>,
}

impl NodeJobs {
    fn from_manifest(manifest: &Manifest, shared: &Shared) -> Option<Self> {
        let jobs_manifest = match manifest.service::<JobsManifest>("jobs") {
            Ok(jobs_manifest) => jobs_manifest?,
            Err(error) => {
                tracing::error!(%error, "Invalid jobs manifest from Orionjs");
                return None;
            }
        };
        let rust_jobs: &HashMap<String, JobDefinition> = &shared.rust_jobs;
        let (overridden, jobs): (Vec<_>, Vec<_>) =
            jobs_manifest.jobs.into_iter().partition(|(name, _)| rust_jobs.contains_key(name) || shared.elsewhere.contains(name));
        if !overridden.is_empty() {
            let names: Vec<_> = overridden.into_iter().map(|(name, _)| name).collect();
            tracing::info!("Jobs defined in Rust and Orionjs run in Rust: {}", names.join(", "));
        }
        let config = jobs_manifest.config;
        if config.n_partitions.unwrap_or(1) > shared.config.n_partitions {
            tracing::warn!(
                "Orionjs jobs use up to {} partitions but Rust claims {}; records in the other partitions wait for the reconciler",
                config.n_partitions.unwrap_or(1),
                shared.config.n_partitions
            );
        }
        let needs_filter =
            config.has_jobs_filter || jobs.iter().any(|(_, job)| job.has_can_take_jobs);
        let max_parallel = jobs
            .iter()
            .filter(|(_, job)| job.job_type == JobType::Event)
            .filter_map(|(name, job)| Some((name.clone(), job.max_parallel_executions_per_server?)))
            .collect();
        let group_of = jobs.iter().map(|(name, job)| (name.clone(), job.workers_group)).collect();
        Some(Self {
            instance_id: manifest.instance_id.clone(),
            names: jobs.into_iter().map(|(name, _)| name).collect(),
            needs_filter,
            max_parallel,
            workers_groups: config.workers_groups,
            group_of,
        })
    }

    pub(crate) fn contains(&self, name: &str) -> bool {
        self.names.iter().any(|known| known == name)
    }

    /// The names that have capacity: their own `maxParallelExecutionsPerServer` and the
    /// `workersCount` of the `startWorkers` call that registered them. Only the current calls'
    /// jobs count, so executions of a stopped call that are still draining block nobody.
    pub(crate) fn names_with_capacity(&self, running_of: impl Fn(&str) -> usize) -> Vec<String> {
        let mut group_running = vec![0; self.workers_groups.len()];
        for name in &self.names {
            if let Some(running) = group_running.get_mut(self.group_of[name]) {
                *running += running_of(name);
            }
        }
        let group_has_capacity = |name: &str| {
            let group = self.group_of[name];
            group_running.get(group).is_some_and(|running| *running < self.workers_groups[group])
        };
        self.names
            .iter()
            .filter(|name| self.max_parallel.get(*name).is_none_or(|max| running_of(name) < *max))
            .filter(|name| group_has_capacity(name))
            .cloned()
            .collect()
    }
}

/// Keeps the Node jobs in sync with the manifest for as long as the scheduler runs.
pub(crate) async fn watch_manifest(
    shared: Arc<Shared>,
    mut manifest: watch::Receiver<Option<Arc<Manifest>>>,
) {
    loop {
        let current = manifest.borrow_and_update().clone();
        apply_manifest(&shared, current.as_deref());
        tokio::select! {
            changed = manifest.changed() => if changed.is_err() { return },
            () = shared.stopped() => return,
        }
    }
}

fn apply_manifest(shared: &Shared, manifest: Option<&Manifest>) {
    let node_jobs = manifest.and_then(|manifest| NodeJobs::from_manifest(manifest, shared));
    if let Some(node_jobs) = &node_jobs {
        tracing::debug!(jobs = ?node_jobs.names, "Orionjs jobs changed");
    }
    let mut state = shared.state();
    let instance_id =
        |jobs: &Option<Arc<NodeJobs>>| jobs.as_ref().map(|jobs| jobs.instance_id.clone());
    if instance_id(&state.node_jobs) != node_jobs.as_ref().map(|jobs| jobs.instance_id.clone()) {
        state.node_paused_until = None;
        state.node_failures = 0;
    }
    state.node_jobs = node_jobs.map(Arc::new);
    drop(state);
    shared.changes.send_modify(|version| *version += 1);
}

pub(crate) fn pause_node(shared: &Shared) {
    let mut state = shared.state();
    let pause = NODE_PAUSE.saturating_mul(1 << state.node_failures.min(4)).min(MAX_NODE_PAUSE);
    state.node_failures += 1;
    state.node_paused_until = Some(Instant::now() + pause);
}

pub(crate) fn node_answered(shared: &Shared) {
    shared.state().node_failures = 0;
}
