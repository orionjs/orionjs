//! Claiming deliveries, running handlers with a heartbeat, and recording the outcome
//! (`claimConcurrentExecutions`, `executeConcurrentAttempt`, `finishConcurrentAttempt*` in JS).

use std::sync::Arc;
use std::sync::atomic::Ordering;

use mongodb::bson::{DateTime, doc};
use mongodb::options::{Hint, ReturnDocument};

use crate::documents::{
    AttemptContext, DeliveryDocument, EventDocument, ExecutionError, date, new_id, now_ms,
};
use crate::error::{HandlerError, PulseError, Result};
use crate::event::ReceivedEvent;
use crate::heartbeat::Heartbeat;
use crate::indexes::deliveries_pending_key;
use crate::pulse::{Handler, HandlerFuture, IN_HANDLER, Inner, LocalSubscription};

const ERROR_NAME_LIMIT: usize = 256;
const ERROR_MESSAGE_LIMIT: usize = 2_048;
const ERROR_STACK_LIMIT: usize = 4_096;

pub(crate) struct ClaimedExecution {
    pub local: Arc<LocalSubscription>,
    pub delivery: DeliveryDocument,
    pub attempt: AttemptContext,
    pub events: Option<Vec<EventDocument>>,
}

fn truncate(value: &str, limit: usize) -> String {
    if value.chars().count() <= limit {
        return value.to_string();
    }
    let mut truncated: String = value.chars().take(limit - 1).collect();
    truncated.push('…');
    truncated
}

/// `serializeExecutionError` in JS.
pub(crate) fn execution_error(error: HandlerError, code: &str) -> ExecutionError {
    ExecutionError {
        code: code.to_string(),
        name: truncate(&error.name, ERROR_NAME_LIMIT),
        message: truncate(&error.message, ERROR_MESSAGE_LIMIT),
        stack: error.stack.map(|stack| truncate(&stack, ERROR_STACK_LIMIT)),
    }
}

/// Runs a handler in its own task, so a panic becomes an error instead of a stuck delivery.
async fn invoke(future: HandlerFuture) -> std::result::Result<(), HandlerError> {
    match tokio::spawn(IN_HANDLER.scope((), future)).await {
        Ok(result) => result,
        Err(error) if error.is_panic() => {
            let panic = error.into_panic();
            let message = panic
                .downcast_ref::<&str>()
                .map(|message| (*message).to_string())
                .or_else(|| panic.downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "unknown panic".to_string());
            Err(HandlerError::new("Error", format!("Handler panicked: {message}")))
        }
        Err(_) => Err(HandlerError::new("Error", "Handler was cancelled")),
    }
}

/// Why an attempt didn't succeed.
enum Failure {
    LockLost(PulseError),
    Handler(HandlerError),
    Pulse(PulseError),
}

impl From<PulseError> for Failure {
    fn from(error: PulseError) -> Self {
        Self::Pulse(error)
    }
}

impl Inner {
    pub(crate) async fn claim_executions(&self, capacity: usize) -> Result<Vec<ClaimedExecution>> {
        if capacity == 0 || now_ms() < self.next_concurrent_claim_at.load(Ordering::SeqCst) {
            return Ok(Vec::new());
        }
        let executions = self.claim_concurrent_executions(capacity).await?;
        let next = if executions.is_empty() { now_ms() + self.options.poll_interval_ms } else { 0 };
        self.next_concurrent_claim_at.store(next, Ordering::SeqCst);
        Ok(executions)
    }

    async fn claim_concurrent_executions(&self, capacity: usize) -> Result<Vec<ClaimedExecution>> {
        let mut executions = Vec::new();
        if let Err(error) = self.claim_into(capacity, &mut executions).await {
            for execution in executions {
                self.abandon_claimed_execution(execution).await;
            }
            return Err(error);
        }
        Ok(executions)
    }

    async fn claim_into(&self, capacity: usize, executions: &mut Vec<ClaimedExecution>) -> Result<()> {
        while self.is_running() && executions.len() < capacity {
            let now = now_ms();
            let eligible: Vec<String> = self
                .state()
                .locals
                .values()
                .filter(|local| {
                    !local.is_unsubscribed()
                        && local.paused_until.load(Ordering::SeqCst) <= now
                        && local.running.load(Ordering::SeqCst) < local.options().max_concurrency
                })
                .map(|local| local.topic.clone())
                .collect();
            if eligible.is_empty() {
                break;
            }
            let claimed = self
                .collections
                .deliveries
                .find_one_and_update(
                    doc! {
                        "consumerGroup": &self.options.consumer_group,
                        "topic": {"$in": eligible},
                        "status": "v2-pending",
                        "nextAttemptAt": {"$lte": date(now)},
                    },
                    doc! {
                        "$inc": {"attempt": 1},
                        "$set": {
                            "status": "v2-processing",
                            "startedAt": date(now),
                            "lockOwner": new_id(),
                            "lockToken": new_id(),
                            "lockedAt": date(now),
                            "lockedUntil": date(now + self.options.lock_timeout_ms),
                            "heartbeatAt": date(now),
                            "updatedAt": date(now),
                        },
                    },
                )
                .hint(Hint::Keys(deliveries_pending_key()))
                .sort(doc! {"nextAttemptAt": 1, "createdAt": 1})
                .return_document(ReturnDocument::After)
                .await?;
            let Some(claimed) = claimed else { break };

            let local = self.state().locals.get(&claimed.topic).cloned();
            let attempt = claimed.attempt_context();
            match (local, attempt) {
                // A handler of the topic may have failed to start while this claim was on its
                // way: the topic is paused again, so the delivery waits.
                (Some(local), Some(attempt))
                    if !local.is_unsubscribed() && local.paused_until.load(Ordering::SeqCst) <= now_ms() =>
                {
                    local.running.fetch_add(1, Ordering::SeqCst);
                    executions.push(ClaimedExecution { local, delivery: claimed, attempt, events: None });
                }
                _ => self.release_unstarted_attempt(&claimed).await?,
            }
        }
        Ok(())
    }

    pub(crate) async fn abandon_claimed_execution(&self, execution: ClaimedExecution) {
        if let Err(error) = self.release_unstarted_attempt(&execution.delivery).await {
            self.report_error(error);
        }
        execution.local.running.fetch_sub(1, Ordering::SeqCst);
    }

    async fn release_unstarted_attempt(&self, delivery: &DeliveryDocument) -> Result<()> {
        let Some(lock_token) = &delivery.lock_token else { return Ok(()) };
        self.collections
            .deliveries
            .update_one(
                doc! {"_id": &delivery.id, "status": "v2-processing", "lockToken": lock_token},
                doc! {
                    "$set": {"status": "v2-pending", "updatedAt": DateTime::now()},
                    "$inc": {"attempt": -1},
                    "$unset": {
                        "startedAt": "",
                        "lockOwner": "",
                        "lockToken": "",
                        "lockedAt": "",
                        "lockedUntil": "",
                        "heartbeatAt": "",
                    },
                },
            )
            .await?;
        Ok(())
    }

    pub(crate) fn start_execution(self: &Arc<Self>, execution: ClaimedExecution) {
        self.active.fetch_add(1, Ordering::SeqCst);
        let inner = self.clone();
        tokio::spawn(async move {
            inner.run_execution(execution).await;
            if inner.active.fetch_sub(1, Ordering::SeqCst) == 1 {
                inner.drained.notify_waiters();
            }
            inner.wake_coordinator();
        });
    }

    async fn run_execution(self: &Arc<Self>, mut execution: ClaimedExecution) {
        let local = execution.local.clone();
        if execution.events.is_none()
            && let Err(error) = self.hydrate_executions(std::slice::from_mut(&mut execution)).await
        {
            if let Err(release) = self.release_unstarted_attempt(&execution.delivery).await {
                self.report_error(release);
            }
            self.report_error(error);
            local.running.fetch_sub(1, Ordering::SeqCst);
            return;
        }
        if let Err(error) = self.execute_attempt(execution).await {
            self.report_error(error);
        }
        local.running.fetch_sub(1, Ordering::SeqCst);
    }

    async fn execute_attempt(self: &Arc<Self>, execution: ClaimedExecution) -> Result<()> {
        let ClaimedExecution { local, delivery, attempt, events } = execution;
        let events = events.unwrap_or_default();
        let expired_event_count = delivery.delivery_event_ids().len().saturating_sub(events.len());
        let heartbeat = Heartbeat::start(self, &delivery.id, attempt);
        let outcome = self.attempt_body(&local, &delivery, &heartbeat, events, expired_event_count).await;
        let failure = match outcome {
            Ok(()) => return Ok(()),
            Err(failure) => failure,
        };
        if let Failure::Handler(error) = &failure
            && let Some(retry_after) = error.retry_after()
            && !heartbeat.lost()
        {
            let retry_after = i64::try_from(retry_after.as_millis()).unwrap_or(i64::MAX);
            local.paused_until.store(now_ms().saturating_add(retry_after), Ordering::SeqCst);
            return self.release_unstarted_attempt(&delivery).await;
        }
        let error = match failure {
            Failure::LockLost(error) => {
                self.report_error(error);
                return Ok(());
            }
            Failure::Handler(error) if heartbeat.lost() => {
                self.report_error(PulseError::Other(format!("{}: {}", error.name, error.message)));
                return Ok(());
            }
            Failure::Pulse(error) if heartbeat.lost() => {
                self.report_error(error);
                return Ok(());
            }
            Failure::Handler(error) => execution_error(error, "handler_error"),
            Failure::Pulse(error) => {
                execution_error(HandlerError::new(error.name(), error.to_string()), "handler_error")
            }
        };
        let finalized = self
            .finish_attempt_with_error(
                &delivery,
                &heartbeat.attempt(),
                &local.options(),
                &error,
                None,
                expired_event_count,
            )
            .await?;
        if finalized.is_none() {
            self.report_error(PulseError::LockLost(format!(
                "Pulse lock was lost while recording an error for delivery {}.",
                delivery.id
            )));
        }
        Ok(())
    }

    async fn attempt_body(
        &self,
        local: &LocalSubscription,
        delivery: &DeliveryDocument,
        heartbeat: &Heartbeat,
        events: Vec<EventDocument>,
        expired_event_count: usize,
    ) -> std::result::Result<(), Failure> {
        if events.is_empty() {
            let error = ExecutionError {
                code: "event_expired".to_string(),
                name: "Error".to_string(),
                message: "The event expired before it could be processed.".to_string(),
                stack: None,
            };
            let finalized = self
                .finish_attempt_with_error(
                    delivery,
                    &heartbeat.attempt(),
                    &local.options(),
                    &error,
                    None,
                    expired_event_count,
                )
                .await?;
            if finalized.is_none() {
                return Err(Failure::LockLost(PulseError::LockLost(format!(
                    "Pulse lock was lost while recording expired events for delivery {}.",
                    delivery.id
                ))));
            }
            return Ok(());
        }

        let attempt = heartbeat.attempt().attempt;
        let received: Vec<ReceivedEvent> = events
            .into_iter()
            .map(|event| ReceivedEvent {
                headers: event.headers_map(),
                id: event.id,
                topic: event.topic,
                data: event.data,
                publisher: event.publisher,
                created_at: event.created_at,
                expires_at: event.expires_at,
                consumer_group: self.options.consumer_group.clone(),
                attempt,
            })
            .collect();
        self.run_handler(&local.handler, received, &delivery.id).await.map_err(Failure::Handler)?;

        if heartbeat.lost() {
            return Err(Failure::LockLost(PulseError::LockLost(format!(
                "Pulse lock was lost while processing delivery {}.",
                delivery.id
            ))));
        }
        let finalized =
            self.finish_attempt_with_success(delivery, &heartbeat.attempt(), expired_event_count).await?;
        if finalized.is_none() {
            return Err(Failure::LockLost(PulseError::LockLost(format!(
                "Pulse lock was lost while acknowledging delivery {}.",
                delivery.id
            ))));
        }
        Ok(())
    }

    /// A batch handler runs once. A single handler runs once per event, in order, and the
    /// delivery fails if any of them failed.
    async fn run_handler(
        &self,
        handler: &Handler,
        events: Vec<ReceivedEvent>,
        delivery_id: &str,
    ) -> std::result::Result<(), HandlerError> {
        let handler = match handler {
            Handler::Batch(handler) => return invoke(handler(events)).await,
            Handler::Single(handler) => handler,
        };
        let mut errors = Vec::new();
        for (index, event) in events.into_iter().enumerate() {
            match invoke(handler(event)).await {
                Err(error) if index == 0 && error.is_not_started() => return Err(error),
                Err(error) => errors.push(error.into_started()),
                Ok(()) => {}
            }
        }
        match errors.len() {
            0 => Ok(()),
            1 => Err(errors.remove(0)),
            count => Err(HandlerError::new(
                "AggregateError",
                format!("{count} event handlers failed in delivery {delivery_id}."),
            )),
        }
    }
}
