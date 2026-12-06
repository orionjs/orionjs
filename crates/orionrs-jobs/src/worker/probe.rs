//! Picks the faster acquisition index, like the adaptive hint probe of dogs: on startup and
//! every 30 minutes it explains the claim query with both hints, three samples each.

use std::sync::Arc;
use std::time::Duration;

use orionrs_core::Result;
use rand::Rng;

use super::Shared;
use crate::repo::AcquisitionHint;

const PROBE_INTERVAL: Duration = Duration::from_secs(30 * 60);
const SAMPLES: usize = 3;

#[derive(Default)]
struct Probe {
    cycle: u64,
    completed_initial: bool,
    pending: Option<AcquisitionHint>,
    pending_wins: u32,
}

pub(super) async fn run(shared: Arc<Shared>) {
    let mut probe = Probe::default();
    let mut changes = shared.changes.subscribe();
    while !shared.is_stopped() {
        let names = shared.all_job_names();
        if names.is_empty() {
            // Node jobs may still come.
            tokio::select! {
                _ = changes.changed() => continue,
                () = shared.stopped() => return,
            }
        }
        run_probe(&shared, &names, &mut probe).await;
        tokio::select! {
            () = tokio::time::sleep(PROBE_INTERVAL) => {}
            () = shared.stopped() => return,
        }
    }
}

async fn run_probe(shared: &Shared, names: &[String], probe: &mut Probe) {
    let first = if probe.cycle % 2 == 0 {
        AcquisitionHint::ByJobName
    } else {
        AcquisitionHint::GlobalPriority
    };
    probe.cycle += 1;
    let samples = tokio::select! {
        samples = sample(shared, names, first) => samples,
        () = shared.stopped() => return,
    };
    let (by_job_name, global_priority) = match samples {
        Ok(samples) => samples,
        Err(error) => {
            probe.pending = None;
            probe.pending_wins = 0;
            tracing::warn!(%error, "Job acquisition hint probe failed; keeping the current hint.");
            return;
        }
    };

    let mut state = shared.state();
    let current = state.hint;
    let median_of = |hint| match hint {
        AcquisitionHint::ByJobName => median(&by_job_name),
        AcquisitionHint::GlobalPriority => median(&global_priority),
    };
    let winner =
        if median_of(current.other()) < median_of(current) { current.other() } else { current };

    if !probe.completed_initial {
        probe.completed_initial = true;
        state.hint = winner;
        probe.pending = None;
        probe.pending_wins = 0;
        tracing::info!("Selected job acquisition hint {winner:?} after startup probe.");
        return;
    }
    if winner == current {
        probe.pending = None;
        probe.pending_wins = 0;
        return;
    }
    if probe.pending == Some(winner) {
        probe.pending_wins += 1;
    } else {
        probe.pending = Some(winner);
        probe.pending_wins = 1;
    }
    if probe.pending_wins >= 2 {
        state.hint = winner;
        probe.pending = None;
        probe.pending_wins = 0;
        tracing::info!("Changed job acquisition hint from {current:?} to {winner:?}.");
    }
}

async fn sample(
    shared: &Shared,
    names: &[String],
    first: AcquisitionHint,
) -> Result<(Vec<f64>, Vec<f64>)> {
    let mut by_job_name = Vec::new();
    let mut global_priority = Vec::new();
    for _ in 0..SAMPLES {
        let partition = rand::rng().random_range(0..shared.config.n_partitions);
        for hint in [first, first.other()] {
            let time = shared.repo.acquisition_execution_time(names, hint, partition).await?;
            match hint {
                AcquisitionHint::ByJobName => by_job_name.push(time),
                AcquisitionHint::GlobalPriority => global_priority.push(time),
            }
        }
    }
    Ok((by_job_name, global_priority))
}

fn median(values: &[f64]) -> f64 {
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    sorted[sorted.len() / 2]
}
