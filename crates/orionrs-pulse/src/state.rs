//! The local state of a Pulse instance: its subscriptions, handlers and discovery leases.

use std::collections::{BTreeMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use futures_util::future::BoxFuture;
use mongodb::bson::DateTime;

use crate::documents::{ResolvedLocal, SubscriptionDocument, options_from_document};
use crate::error::HandlerError;
use crate::event::{ReceivedEvent, SubscriptionInfo};
use crate::options::{ReceiverMode, ResolvedSubscribeOptions};

pub(crate) type HandlerFuture = BoxFuture<'static, Result<(), HandlerError>>;
pub(crate) type SingleHandler = Arc<dyn Fn(ReceivedEvent) -> HandlerFuture + Send + Sync>;
pub(crate) type BatchHandler = Arc<dyn Fn(Vec<ReceivedEvent>) -> HandlerFuture + Send + Sync>;

pub(crate) enum Handler {
    Single(SingleHandler),
    Batch(BatchHandler),
}

impl Handler {
    pub fn mode(&self) -> ReceiverMode {
        match self {
            Self::Single(_) => ReceiverMode::Single,
            Self::Batch(_) => ReceiverMode::Batch,
        }
    }
}

tokio::task_local! {
    /// Set while a handler runs, so `close()` from a handler doesn't wait for itself.
    pub(crate) static IN_HANDLER: ();
}

pub(crate) struct LocalSubscription {
    pub topic: String,
    pub handler: Handler,
    pub configured_max_concurrency: usize,
    pub running: AtomicUsize,
    pub unsubscribed: AtomicBool,
    /// Milliseconds. Not claimed until then, after a handler that couldn't start.
    pub paused_until: AtomicI64,
    pub(crate) current: Mutex<ResolvedLocal>,
}

impl LocalSubscription {
    pub fn document(&self) -> SubscriptionDocument {
        lock(&self.current).document.clone()
    }

    pub fn options(&self) -> ResolvedSubscribeOptions {
        lock(&self.current).options.clone()
    }

    pub fn is_unsubscribed(&self) -> bool {
        self.unsubscribed.load(Ordering::SeqCst)
    }

    /// `updateLocalSubscription` in JS.
    pub fn update(&self, document: SubscriptionDocument) {
        let options = options_from_document(&document, self.configured_max_concurrency);
        *lock(&self.current) = ResolvedLocal { document, options };
    }

    pub(crate) fn info(&self) -> SubscriptionInfo {
        let current = lock(&self.current);
        let options = &current.options;
        SubscriptionInfo {
            id: current.document.id.clone(),
            topic: current.document.topic.clone(),
            consumer_group: current.document.consumer_group.clone(),
            config_version: options.config_version,
            offset_reset: options.offset_reset,
            delivery: options.delivery,
            max_retries: options.max_retries,
            retry_delay_ms: options.retry_delay_ms,
            retry_backoff_multiplier: options.retry_backoff_multiplier,
            max_concurrency: options.max_concurrency,
            receiver_mode: options.receiver_mode,
            batch_size: options.batch_size,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct DiscoveryLease {
    pub subscription_id: String,
    pub lock_token: String,
    pub locked_until: DateTime,
}

#[derive(Default)]
pub(crate) struct State {
    pub locals: BTreeMap<String, Arc<LocalSubscription>>,
    pub subscribing: HashSet<String>,
    pub leases: BTreeMap<String, DiscoveryLease>,
    pub local_revision: u64,
    /// Milliseconds; `i64::MAX` means never.
    pub discovery_refresh_at: i64,
    pub discovery_request_revision: u64,
}

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
