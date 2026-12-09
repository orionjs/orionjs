use std::sync::Arc;

use orionrs_core::Result;
use orionrs_mongo::bson::DateTime;
use rand::Rng;
use tokio::sync::watch;

use super::Shared;
use crate::definition::{Kind, add};
use crate::executor;
use crate::repo::{AcquisitionHint, Claimed};

enum Wait {
    /// Nothing to claim: wait `poll_interval`.
    Poll,
    /// Every worker or job is at capacity: wait for an execution to finish.
    Capacity,
}

pub(super) async fn run(shared: Arc<Shared>) {
    let retention = shared.config.max_tries_reached_retention;
    let repo = shared.repo.clone();
    let names = shared.job_names();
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
    while !shared.is_stopped() {
        // Seen before claiming, so a change during the claims ends the wait right away.
        capacity.borrow_and_update();
        let wait = claim_until_idle(&shared, &mut misses).await.unwrap_or_else(|error| {
            tracing::error!(%error, "Error in job scheduler.");
            misses = 0;
            Wait::Poll
        });
        if shared.is_stopped() {
            return;
        }
        wait_for(&shared, wait, &mut capacity).await;
    }
}

/// Upserts the records of the recurrent jobs, retrying until it works or the scheduler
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
    for job in shared.jobs.values() {
        if let Kind::Recurrent { priority, .. } = job.kind {
            let partition = rand::rng().random_range(0..shared.config.n_partitions);
            shared.repo.ensure_recurrent_record(&job.name, priority, partition).await?;
        }
    }
    Ok(())
}

async fn claim_until_idle(shared: &Arc<Shared>, misses: &mut u32) -> Result<Wait> {
    loop {
        let names = get_candidates(shared);
        if names.is_empty() {
            return Ok(if shared.active() > 0 { Wait::Capacity } else { Wait::Poll });
        }

        let hint = if names.len() < shared.jobs.len() {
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

/// The job names that can be claimed now: none when every worker is busy, otherwise the ones
/// under their `max_parallel_executions_per_server`.
fn get_candidates(shared: &Shared) -> Vec<String> {
    let state = shared.state();
    if state.running >= shared.config.workers_count {
        return Vec::new();
    }
    shared
        .jobs
        .values()
        .filter(|job| job.max_parallel().is_none_or(|max| state.running_of(&job.name) < max))
        .map(|job| job.name.clone())
        .collect()
}

fn start_execution(shared: &Arc<Shared>, claimed: Claimed) {
    let name = claimed.job.name.clone();
    if let Some(job) = shared.jobs.get(&name) {
        let guard = shared.reserve(&name);
        tokio::spawn(executor::execute(shared.clone(), job.clone(), claimed.job, guard));
        return;
    }
    // Only its own job names are claimed, so this doesn't happen; give it back just in case.
    let shared = shared.clone();
    tokio::spawn(async move {
        let next_run_at = add(DateTime::now(), shared.config.retry_delay());
        if let Err(error) = shared.repo.release_claim(&claimed.job, next_run_at, Some(claimed.locked_until)).await {
            tracing::error!(%error, "Error releasing job \"{}\"", claimed.job.name);
        }
    });
}

async fn wait_for(shared: &Shared, wait: Wait, capacity: &mut watch::Receiver<u64>) {
    let sleep = tokio::time::sleep(shared.config.poll_interval);
    match wait {
        Wait::Poll => tokio::select! {
            () = sleep => {}
            () = shared.stopped() => {}
        },
        Wait::Capacity => tokio::select! {
            () = sleep => {}
            _ = capacity.changed() => {}
            () = shared.stopped() => {}
        },
    }
}
