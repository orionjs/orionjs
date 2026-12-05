//! Repairs records whose partition is missing or out of range, like the partition reconciler
//! of dogs: 500 at a time, again right away while there is work, otherwise every ~5 minutes.

use std::sync::Arc;
use std::time::Duration;

use rand::Rng;

use super::Shared;

const BATCH_SIZE: u64 = 500;
const BATCH_PAUSE: Duration = Duration::from_millis(250);
const INTERVAL: Duration = Duration::from_secs(5 * 60);
const JITTER_MS: u64 = 30_000;

pub(super) async fn run(shared: Arc<Shared>) {
    let mut changes = shared.changes.subscribe();
    while !shared.is_stopped() {
        let names = shared.all_job_names();
        let modified = shared
            .repo
            .reconcile_partitions(&names, shared.config.n_partitions, BATCH_SIZE as i64)
            .await
            .unwrap_or_else(|error| {
                tracing::warn!(%error, "Job partition reconciliation failed; it will be retried.");
                0
            });
        let delay = if modified >= BATCH_SIZE {
            BATCH_PAUSE
        } else {
            INTERVAL + Duration::from_millis(rand::thread_rng().gen_range(0..=JITTER_MS))
        };
        // New Node jobs are reconciled right away.
        tokio::select! {
            _ = tokio::time::sleep(delay) => {}
            _ = changes.changed() => {}
            _ = shared.stopped() => return,
        }
    }
}
