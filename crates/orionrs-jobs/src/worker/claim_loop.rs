use std::sync::Arc;

use orionrs_core::Result;
use orionrs_mongo::bson::DateTime;
use rand::Rng;
use tokio::sync::watch;
use tokio::time::Instant;

use super::{Pool, Shared};
use crate::definition::{Kind, add};
use crate::repo::{AcquisitionHint, Claimed};
use crate::{executor, node};

enum Wait {
    /// Nothing to claim: wait `poll_interval`.
    Poll,
    /// Every pool or job is at capacity: wait for an execution to finish.
    Capacity,
}

/// The job names that can be claimed now, by pool.
struct Candidates {
    rust: Vec<String>,
    node: Vec<String>,
    node_needs_filter: bool,
    total: usize,
}

pub(super) async fn run(shared: Arc<Shared>) {
    // Only the Rust jobs: Node applies the retention of each startWorkers call to its own.
    let retention = shared.config.max_tries_reached_retention;
    let repo = shared.repo.clone();
    let names: Vec<String> = shared.rust_jobs.keys().cloned().collect();
    tokio::spawn(async move {
        if let Err(error) = repo.ensure_max_tries_reached_retention(&names, retention).await {
            tracing::error!(%error, "Error ensuring maxTriesReached retention");
        }
    });

    if !ensure_records(&shared).await {
        return;
    }
    tracing::info!("Starting job scheduler with concurrency {}", shared.config.workers_count);

    let mut misses = 0;
    let mut capacity = shared.capacity.subscribe();
    let mut changes = shared.changes.subscribe();
    while !shared.is_stopped() {
        // Seen before claiming, so a change during the claims ends the wait right away.
        capacity.borrow_and_update();
        changes.borrow_and_update();
        let wait = claim_until_idle(&shared, &mut misses).await.unwrap_or_else(|error| {
            tracing::error!(%error, "Error in job scheduler.");
            misses = 0;
            Wait::Poll
        });
        if shared.is_stopped() {
            return;
        }
        wait_for(&shared, wait, &mut capacity, &mut changes).await;
    }
}

/// Upserts the records of the Rust recurrent jobs, retrying until it works or the scheduler
/// stops. Returns `false` if it stopped.
async fn ensure_records(shared: &Shared) -> bool {
    loop {
        match try_ensure_records(shared).await {
            Ok(()) => return true,
            Err(error) => {
                tracing::error!(%error, "Error ensuring the recurrent job records, retrying");
            }
        }
        tokio::select! {
            () = tokio::time::sleep(shared.config.poll_interval) => {}
            () = shared.stopped() => return false,
        }
    }
}

async fn try_ensure_records(shared: &Shared) -> Result<()> {
    shared.repo.ensure_indexes().await;
    for job in shared.rust_jobs.values() {
        if let Kind::Recurrent { priority, .. } = job.kind {
            let partition = rand::rng().random_range(0..shared.config.n_partitions);
            shared.repo.ensure_recurrent_record(&job.name, priority, partition).await?;
        }
    }
    Ok(())
}

async fn claim_until_idle(shared: &Arc<Shared>, misses: &mut u32) -> Result<Wait> {
    loop {
        let candidates = get_candidates(shared);
        if candidates.rust.is_empty() && candidates.node.is_empty() {
            return Ok(if shared.active() > 0 { Wait::Capacity } else { Wait::Poll });
        }

        let mut names = candidates.rust;
        if candidates.node_needs_filter && !candidates.node.is_empty() {
            let filtered = tokio::select! {
                names = node::filter(shared, candidates.node) => names,
                () = shared.stopped() => return Ok(Wait::Poll),
            };
            names.extend(filtered);
        } else {
            names.extend(candidates.node);
        }
        if names.is_empty() {
            return Ok(Wait::Poll);
        }

        let hint = if names.len() < candidates.total {
            AcquisitionHint::ByJobName
        } else {
            shared.state().hint
        };
        let partition = shared.next_partition();
        let claimed =
            shared.repo.claim(&names, shared.config.default_lock_time, hint, partition).await?;
        let Some(claimed) = claimed else {
            *misses += 1;
            tracing::debug!("No job to run in partition {partition}");
            if *misses >= shared.config.n_partitions {
                *misses = 0;
                return Ok(Wait::Poll);
            }
            continue;
        };

        *misses = 0;
        // A claim in flight when stop() was called is committed: it runs and stop() waits for it.
        start_execution(shared, claimed);
        if shared.is_stopped() {
            return Ok(Wait::Poll);
        }
    }
}

fn get_candidates(shared: &Shared) -> Candidates {
    let state = shared.state();
    let mut candidates = Candidates {
        rust: Vec::new(),
        node: Vec::new(),
        node_needs_filter: false,
        total: shared.rust_jobs.len(),
    };
    if state.rust_running < shared.config.workers_count {
        candidates.rust = shared
            .rust_jobs
            .values()
            .filter(|job| job.max_parallel().is_none_or(|max| state.running_of(&job.name) < max))
            .map(|job| job.name.clone())
            .collect();
    }

    let Some(node_jobs) = &state.node_jobs else {
        return candidates;
    };
    candidates.total += node_jobs.names.len();
    let paused = state.node_paused_until.is_some_and(|until| Instant::now() < until);
    if paused || shared.node.is_none() {
        return candidates;
    }
    candidates.node_needs_filter = node_jobs.needs_filter;
    candidates.node = node_jobs.names_with_capacity(|name| state.running_of(name));
    candidates
}

fn start_execution(shared: &Arc<Shared>, claimed: Claimed) {
    let name = claimed.job.name.clone();
    if let Some(job) = shared.rust_jobs.get(&name) {
        let guard = shared.reserve(Pool::Rust, &name);
        tokio::spawn(executor::execute(shared.clone(), job.clone(), claimed.job, guard));
        return;
    }

    let node_jobs = shared.state().node_jobs.clone();
    match (&shared.node, node_jobs) {
        (Some(node), Some(node_jobs)) if node_jobs.contains(&name) => {
            let guard = shared.reserve(Pool::Node, &name);
            tokio::spawn(node::dispatch(shared.clone(), node.clone(), claimed, guard));
        }
        _ => {
            // Node stopped defining it between the claim's query and now.
            let shared = shared.clone();
            tokio::spawn(async move {
                let next_run_at = add(DateTime::now(), shared.config.retry_delay());
                if let Err(error) = shared
                    .repo
                    .release_claim(&claimed.job, next_run_at, Some(claimed.locked_until))
                    .await
                {
                    tracing::error!(%error, "Error releasing job \"{}\"", claimed.job.name);
                }
            });
        }
    }
}

async fn wait_for(
    shared: &Shared,
    wait: Wait,
    capacity: &mut watch::Receiver<u64>,
    changes: &mut watch::Receiver<u64>,
) {
    let sleep = tokio::time::sleep(shared.config.poll_interval);
    match wait {
        Wait::Poll => tokio::select! {
            () = sleep => {}
            _ = changes.changed() => {}
            () = shared.stopped() => {}
        },
        // Also wakes after poll_interval, so a pause of the Node pool ends.
        Wait::Capacity => tokio::select! {
            () = sleep => {}
            _ = capacity.changed() => {}
            _ = changes.changed() => {}
            () = shared.stopped() => {}
        },
    }
}
