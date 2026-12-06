//! Recording the outcome of an attempt: acknowledged, retried later or dead-lettered
//! (`finishConcurrentAttemptWithSuccess` / `WithError` in JS).

use std::sync::atomic::Ordering;

use mongodb::bson::{DateTime, Document, doc};
use mongodb::options::ReturnDocument;

use crate::documents::{
    AttemptContext, DeliveryDocument, ExecutionError, date, int_to_js, js_int, js_to_int, new_id, now_ms,
};
use crate::error::Result;
use crate::options::{DeliveryMode, ResolvedSubscribeOptions};
use crate::pulse::Inner;

const ATTEMPT_HISTORY_LIMIT: i32 = 10;

fn attempt_unset() -> Document {
    doc! {
        "attemptId": "",
        "attemptCreatedAt": "",
        "nextAttemptAt": "",
        "startedAt": "",
        "lockOwner": "",
        "lockToken": "",
        "lockedAt": "",
        "lockedUntil": "",
        "heartbeatAt": "",
    }
}

fn attempt_outcome(
    attempt: &AttemptContext,
    status: &str,
    ended_at: DateTime,
    error: Option<&ExecutionError>,
    expired_event_count: usize,
) -> Document {
    let mut outcome = doc! {
        "_id": &attempt.id,
        "attempt": js_int(attempt.attempt),
        "status": status,
        "createdAt": attempt.created_at,
        "nextAttemptAt": attempt.next_attempt_at,
        "startedAt": attempt.started_at,
        "lockedAt": attempt.locked_at,
        "lockedUntil": attempt.locked_until,
        "heartbeatAt": attempt.heartbeat_at,
        "lockOwner": &attempt.lock_owner,
        "lockToken": &attempt.lock_token,
        "endedAt": ended_at,
        "durationMs": js_int(ended_at.timestamp_millis() - attempt.started_at.timestamp_millis()),
    };
    if let Some(error) = error {
        outcome.insert("error", error.to_document());
    }
    if expired_event_count > 0 {
        outcome.insert("expiredEventCount", count_i32(expired_event_count));
    }
    outcome
}

fn push_outcome(outcome: Document) -> Document {
    doc! {"attempts": {"$each": [outcome], "$slice": -ATTEMPT_HISTORY_LIMIT}}
}

impl Inner {
    pub(crate) async fn finish_attempt_with_success(
        &self,
        delivery: &DeliveryDocument,
        attempt: &AttemptContext,
        expired_event_count: usize,
    ) -> Result<Option<DeliveryDocument>> {
        let ended_at = DateTime::now();
        let expires_at =
            self.options.history_retention_ms.map(|retention| date(ended_at.timestamp_millis() + retention));
        let mut set = doc! {
            "status": "v2-success",
            "finalAttempt": js_int(attempt.attempt),
            "updatedAt": ended_at,
            "endedAt": ended_at,
        };
        let mut unset = attempt_unset();
        unset.insert("error", "");
        match expires_at {
            Some(expires_at) => set.insert("expiresAt", expires_at),
            None => unset.insert("expiresAt", ""),
        };
        if expired_event_count > 0 {
            set.insert("expiredEventCount", count_i32(expired_event_count));
        } else {
            unset.insert("expiredEventCount", "");
        }
        let outcome = attempt_outcome(attempt, "success", ended_at, None, expired_event_count);
        let update = doc! {"$set": set, "$push": push_outcome(outcome), "$unset": unset};
        let filter = doc! {"_id": &delivery.id, "status": "v2-processing", "lockToken": &attempt.lock_token};
        self.finish(filter, update).await
    }

    pub(crate) async fn finish_attempt_with_error(
        &self,
        delivery: &DeliveryDocument,
        attempt: &AttemptContext,
        options: &ResolvedSubscribeOptions,
        error: &ExecutionError,
        expired_before: Option<DateTime>,
        expired_event_count: usize,
    ) -> Result<Option<DeliveryDocument>> {
        let ended_at = DateTime::now();
        let terminal = error.code == "event_expired"
            || options.delivery == DeliveryMode::AtMostOnce
            || attempt.attempt > options.max_retries;
        let expires_at = if terminal {
            self.options.history_retention_ms.map(|retention| date(ended_at.timestamp_millis() + retention))
        } else {
            None
        };
        let exponent = int_to_js((attempt.attempt - 1).max(0));
        let delay = options.retry_delay_ms * options.retry_backoff_multiplier.powf(exponent);

        let mut filter =
            doc! {"_id": &delivery.id, "status": "v2-processing", "lockToken": &attempt.lock_token};
        if let Some(expired_before) = expired_before {
            filter.insert("lockedUntil", doc! {"$lte": expired_before});
        }
        let mut unset = attempt_unset();
        let mut set = if terminal {
            let mut set = doc! {
                "status": "v2-error",
                "finalAttempt": js_int(attempt.attempt),
                "error": error.to_document(),
                "updatedAt": ended_at,
                "endedAt": ended_at,
            };
            if expired_event_count > 0 {
                set.insert("expiredEventCount", count_i32(expired_event_count));
            }
            set
        } else {
            for field in ["attemptId", "attemptCreatedAt", "nextAttemptAt"] {
                unset.remove(field);
            }
            doc! {
                "status": "v2-pending",
                "attemptId": new_id(),
                "attemptCreatedAt": ended_at,
                "nextAttemptAt": date(js_to_int(int_to_js(now_ms()) + delay)),
                "updatedAt": ended_at,
            }
        };
        match expires_at {
            Some(expires_at) => set.insert("expiresAt", expires_at),
            None => unset.insert("expiresAt", ""),
        };
        let outcome = attempt_outcome(attempt, "error", ended_at, Some(error), expired_event_count);
        let update = doc! {"$set": set, "$push": push_outcome(outcome), "$unset": unset};
        self.finish(filter, update).await
    }

    async fn finish(&self, filter: Document, update: Document) -> Result<Option<DeliveryDocument>> {
        let result = self
            .collections
            .deliveries
            .find_one_and_update(filter, update)
            .return_document(ReturnDocument::After)
            .await?;
        if result.is_some() {
            self.next_concurrent_claim_at.store(0, Ordering::SeqCst);
            self.wake_coordinator();
        }
        Ok(result)
    }
}

/// A count stored as Int32, like the JS package does.
fn count_i32(count: usize) -> i32 {
    i32::try_from(count).unwrap_or(i32::MAX)
}
