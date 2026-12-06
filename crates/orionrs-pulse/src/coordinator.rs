//! The coordinator loop: discovery, reaping, cleanup and claiming, one pass at a time
//! (`runCoordinator` / `coordinateOnce` in JS).

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use futures_util::TryStreamExt;
use mongodb::bson::doc;

use crate::documents::{EventDocument, now_ms};
use crate::error::Result;
use crate::execution::ClaimedExecution;
use crate::pulse::Inner;

const DELIVERY_CLEANUP_INTERVAL_MS: i64 = 60_000;

/// Scheduling state only the coordinator task touches.
pub(crate) struct Coordinator {
    pub discovery_topic_offset: usize,
    pub cleanup_topic_offset: usize,
    pub handled_discovery_revision: u64,
    pub next_discovery_at: i64,
    pub next_reap_at: i64,
    pub next_cleanup_at: i64,
}

pub(crate) async fn run(inner: Arc<Inner>) {
    let mut coordinator = Coordinator {
        discovery_topic_offset: 0,
        cleanup_topic_offset: 0,
        handled_discovery_revision: 0,
        next_discovery_at: 0,
        next_reap_at: 0,
        next_cleanup_at: now_ms() + DELIVERY_CLEANUP_INTERVAL_MS,
    };
    while inner.is_running() {
        match inner.coordinate_once(&mut coordinator).await {
            Ok(true) => {}
            Ok(false) => inner.wait_for_coordinator().await,
            Err(error) => {
                inner.report_error(error);
                inner.wait_for_coordinator().await;
            }
        }
    }
}

/// Picks up to `limit` items starting at `offset`, wrapping around.
pub(crate) fn circular_batch<T: Clone>(items: &[T], offset: usize, limit: usize) -> Vec<T> {
    if items.is_empty() || limit == 0 {
        return Vec::new();
    }
    let start = offset % items.len();
    let count = items.len().min(limit);
    (0..count).map(|index| items[(start + index) % items.len()].clone()).collect()
}

impl Inner {
    async fn coordinate_once(self: &Arc<Self>, coordinator: &mut Coordinator) -> Result<bool> {
        if self.state().locals.is_empty() {
            return Ok(false);
        }

        let requested_revision = self.state().discovery_request_revision;
        let should_scan = requested_revision != coordinator.handled_discovery_revision
            || now_ms() >= coordinator.next_discovery_at;
        let discovery = self.discover_events(coordinator, should_scan).await?;
        if should_scan || discovery.scanned {
            coordinator.handled_discovery_revision = requested_revision;
            coordinator.next_discovery_at =
                if discovery.has_more { 0 } else { now_ms() + self.options.poll_interval_ms };
        }

        let leader_topics: Vec<String> = {
            let state = self.state();
            state.leases.keys().filter(|topic| state.locals.contains_key(*topic)).cloned().collect()
        };
        let mut reaped = 0;
        let mut cleaned = 0;
        if !leader_topics.is_empty() {
            let now = now_ms();
            if now >= coordinator.next_reap_at {
                reaped = self.reap_expired_attempts(coordinator, &leader_topics).await?;
            }
            if now >= coordinator.next_cleanup_at {
                cleaned = self.cleanup_successful_deliveries(coordinator, &leader_topics).await?;
            }
        }

        let capacity = self.options.worker_count.saturating_sub(self.active.load(Ordering::SeqCst));
        let mut executions = if capacity > 0 { self.claim_executions(capacity).await? } else { Vec::new() };
        if !executions.is_empty()
            && let Err(error) = self.hydrate_executions(&mut executions).await
        {
            for execution in executions {
                self.abandon_claimed_execution(execution).await;
            }
            return Err(error);
        }
        let mut dispatched = false;
        let mut executions = executions.into_iter();
        for execution in executions.by_ref() {
            if !self.is_running() {
                self.abandon_claimed_execution(execution).await;
                continue;
            }
            self.start_execution(execution);
            dispatched = true;
        }
        Ok(discovery.discovered || reaped > 0 || cleaned > 0 || dispatched)
    }

    /// Loads the events of claimed executions with one query.
    pub(crate) async fn hydrate_executions(&self, executions: &mut [ClaimedExecution]) -> Result<()> {
        let mut event_ids: Vec<String> = Vec::new();
        for execution in executions.iter() {
            for id in execution.delivery.delivery_event_ids() {
                if !event_ids.contains(&id) {
                    event_ids.push(id);
                }
            }
        }
        if event_ids.is_empty() {
            return Ok(());
        }
        let events: Vec<EventDocument> =
            self.collections.events.find(doc! {"_id": {"$in": event_ids}}).await?.try_collect().await?;
        let by_id: HashMap<&str, &EventDocument> =
            events.iter().map(|event| (event.id.as_str(), event)).collect();
        for execution in executions.iter_mut() {
            let ids = execution.delivery.delivery_event_ids();
            execution.events = Some(
                ids.iter().filter_map(|id| by_id.get(id.as_str()).map(|event| (*event).clone())).collect(),
            );
        }
        Ok(())
    }

    pub(crate) async fn wait_for_coordinator(&self) {
        if !self.is_running() {
            return;
        }
        let lease_renewal_interval = (self.options.discovery_lock_timeout_ms / 3).max(1);
        let wait_ms = if self.state().leases.is_empty() {
            self.options.poll_interval_ms
        } else {
            self.options.poll_interval_ms.min(lease_renewal_interval)
        };
        let _ = tokio::time::timeout(Duration::from_millis(wait_ms.max(0).unsigned_abs()), self.wake.notified()).await;
    }
}
