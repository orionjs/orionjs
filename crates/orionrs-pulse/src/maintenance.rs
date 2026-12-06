//! Work the discovery leader does for its topics: reaping attempts whose worker died and
//! deleting acknowledged deliveries behind the cursor (`reapExpiredAttempts`,
//! `cleanupSuccessfulDeliveries` in JS).

use futures_util::TryStreamExt;
use mongodb::bson::{Bson, Document, doc};
use mongodb::options::Hint;
use rand::Rng;

use crate::coordinator::{Coordinator, circular_batch};
use crate::documents::{
    DeliveryDocument, ExecutionError, SubscriptionDocument, date, int_to_js, js_to_int, now_ms,
    options_from_document,
};
use crate::error::Result;
use crate::indexes::{
    deliveries_processing_key, deliveries_sequence_acquisition_key, subscriptions_group_topic_key,
};
use crate::pulse::Inner;

const RECONCILIATION_BATCH_SIZE: usize = 25;
const MAX_REAPER_IDLE_INTERVAL_MS: i64 = 10_000;
const DELIVERY_CLEANUP_BATCH_SIZE: usize = 1_000;
const DELIVERY_CLEANUP_INTERVAL_MS: i64 = 60_000;
const CLEANUP_TOPIC_BATCH_SIZE: usize = 50;

impl Inner {
    pub(crate) async fn reap_expired_attempts(
        &self,
        coordinator: &mut Coordinator,
        topics: &[String],
    ) -> Result<usize> {
        if topics.is_empty() {
            return Ok(0);
        }
        let reaped = self.reap_expired_concurrent_attempts(topics, RECONCILIATION_BATCH_SIZE).await?;
        if reaped == RECONCILIATION_BATCH_SIZE {
            coordinator.next_reap_at = 0;
            return Ok(reaped);
        }
        let idle = self
            .options
            .poll_interval_ms
            .max(MAX_REAPER_IDLE_INTERVAL_MS.min((self.options.lock_timeout_ms / 3).max(10)));
        let jitter = js_to_int(rand::rng().random::<f64>() * int_to_js(idle) * 0.2);
        coordinator.next_reap_at = now_ms() + idle + jitter;
        Ok(reaped)
    }

    /// Fails the attempts whose lock expired (the worker died), so they retry or dead-letter.
    async fn reap_expired_concurrent_attempts(&self, topics: &[String], limit: usize) -> Result<usize> {
        let now = date(now_ms());
        let candidates: Vec<DeliveryDocument> = self
            .collections
            .deliveries
            .find(doc! {
                "consumerGroup": &self.options.consumer_group,
                "topic": {"$in": topics},
                "status": "v2-processing",
                "lockedUntil": {"$lte": now},
            })
            .hint(Hint::Keys(deliveries_processing_key()))
            .sort(doc! {"lockedUntil": 1})
            .limit(i64::try_from(limit).unwrap_or(i64::MAX))
            .await?
            .try_collect()
            .await?;
        let mut reaped = 0;
        for delivery in candidates {
            let Some(attempt) = delivery.attempt_context() else { continue };
            let local = self.state().locals.get(&delivery.topic).cloned();
            let options = if let Some(local) = local {
                local.options()
            } else {
                let subscription: Option<SubscriptionDocument> = self
                    .collections
                    .subscriptions
                    .find_one(doc! {"consumerGroup": &delivery.consumer_group, "topic": &delivery.topic})
                    .hint(Hint::Keys(subscriptions_group_topic_key()))
                    .await?;
                let Some(subscription) = subscription else { continue };
                options_from_document(&subscription, self.options.worker_count)
            };
            let error = ExecutionError {
                code: "worker_lost".to_string(),
                name: "Error".to_string(),
                message: "The worker lock expired before the attempt completed.".to_string(),
                stack: None,
            };
            let result =
                self.finish_attempt_with_error(&delivery, &attempt, &options, &error, Some(now), 0).await?;
            if result.is_some() {
                reaped += 1;
            }
        }
        Ok(reaped)
    }

    /// Deletes acknowledged deliveries at or behind the discovery cursor.
    pub(crate) async fn cleanup_successful_deliveries(
        &self,
        coordinator: &mut Coordinator,
        topics: &[String],
    ) -> Result<u64> {
        coordinator.next_cleanup_at = now_ms() + DELIVERY_CLEANUP_INTERVAL_MS;
        if topics.is_empty() {
            return Ok(0);
        }
        let selected = circular_batch(topics, coordinator.cleanup_topic_offset, CLEANUP_TOPIC_BATCH_SIZE);
        let advance = if selected.len() == topics.len() { 1 } else { selected.len() };
        coordinator.cleanup_topic_offset = (coordinator.cleanup_topic_offset + advance) % topics.len();

        let subscriptions: Vec<SubscriptionDocument> = self
            .collections
            .subscriptions
            .find(doc! {
                "consumerGroup": &self.options.consumer_group,
                "topic": {"$in": &selected},
                "discoveryLockOwner": &self.coordinator_id,
                "discoveryLockedUntil": {"$gt": date(now_ms())},
            })
            .hint(Hint::Keys(subscriptions_group_topic_key()))
            .await?
            .try_collect()
            .await?;

        let mut candidate_ids: Vec<Bson> = Vec::new();
        for topic in &selected {
            let Some(subscription) = subscriptions.iter().find(|subscription| &subscription.topic == topic)
            else {
                continue;
            };
            let Some(cursor) = subscription.cursor_sequence else { continue };
            let mut branches = vec![doc! {"eventSequence": {"$lt": cursor}}];
            if let Some(event_id) = &subscription.cursor_sequence_event_id {
                branches.push(doc! {"eventSequence": cursor, "eventId": {"$lte": event_id}});
            }
            let mut filter = doc! {
                "consumerGroup": &self.options.consumer_group,
                "topic": topic,
                "status": "v2-success",
            };
            if self.options.history_retention_ms.is_some() {
                filter.insert("expiresAt", doc! {"$exists": true});
            }
            filter.insert("$or", branches);
            let remaining = DELIVERY_CLEANUP_BATCH_SIZE - candidate_ids.len();
            let candidates: Vec<Document> = self
                .collections
                .raw_deliveries()
                .find(filter)
                .projection(doc! {"_id": 1})
                .hint(Hint::Keys(deliveries_sequence_acquisition_key()))
                .limit(i64::try_from(remaining).unwrap_or(i64::MAX))
                .await?
                .try_collect()
                .await?;
            candidate_ids.extend(candidates.into_iter().filter_map(|document| document.get("_id").cloned()));
            if candidate_ids.len() == DELIVERY_CLEANUP_BATCH_SIZE {
                break;
            }
        }
        if candidate_ids.is_empty() {
            return Ok(0);
        }
        let result = self.collections.deliveries.delete_many(doc! {"_id": {"$in": candidate_ids}}).await?;
        Ok(result.deleted_count)
    }
}
