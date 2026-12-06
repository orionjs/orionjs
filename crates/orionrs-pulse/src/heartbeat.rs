//! The handler lock: renewed every third of the lock timeout while a handler runs.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use mongodb::bson::doc;

use crate::documents::{AttemptContext, date, now_ms};
use crate::pulse::{Inner, lock};

/// Renews the handler lock every third of the lock timeout while the handler runs.
pub(crate) struct Heartbeat {
    lock_lost: Arc<AtomicBool>,
    attempt: Arc<Mutex<AttemptContext>>,
    task: tokio::task::JoinHandle<()>,
}

impl Heartbeat {
    pub fn start(inner: &Arc<Inner>, delivery_id: &str, attempt: AttemptContext) -> Self {
        let lock_lost = Arc::new(AtomicBool::new(false));
        let attempt = Arc::new(Mutex::new(attempt));
        let period = Duration::from_millis((inner.options.lock_timeout_ms / 3).max(10).unsigned_abs());
        let task = tokio::spawn({
            let (inner, lock_lost, attempt) = (inner.clone(), lock_lost.clone(), attempt.clone());
            let delivery_id = delivery_id.to_string();
            async move {
                let mut interval = tokio::time::interval_at(tokio::time::Instant::now() + period, period);
                interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
                while !lock_lost.load(Ordering::SeqCst) {
                    interval.tick().await;
                    let token = lock(&attempt).lock_token.clone();
                    let now = now_ms();
                    let locked_until = date(now + inner.options.lock_timeout_ms);
                    let result = inner
                        .collections
                        .deliveries
                        .update_one(
                            doc! {"_id": &delivery_id, "status": "v2-processing", "lockToken": token},
                            doc! {"$set": {"heartbeatAt": date(now), "lockedUntil": locked_until}},
                        )
                        .await;
                    match result {
                        Ok(result) if result.modified_count == 0 => lock_lost.store(true, Ordering::SeqCst),
                        Ok(_) => {
                            let mut attempt = lock(&attempt);
                            attempt.heartbeat_at = date(now);
                            attempt.locked_until = locked_until;
                        }
                        Err(error) => inner.report_error(error.into()),
                    }
                }
            }
        });
        Self { lock_lost, attempt, task }
    }

    pub fn lost(&self) -> bool {
        self.lock_lost.load(Ordering::SeqCst)
    }

    pub fn attempt(&self) -> AttemptContext {
        lock(&self.attempt).clone()
    }
}

impl Drop for Heartbeat {
    fn drop(&mut self) {
        self.task.abort();
    }
}
