//! The Pulse client: connect, publish, subscribe and close.

use std::collections::HashMap;
use std::future::Future;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use futures_util::FutureExt;
use mongodb::bson::{Bson, DateTime, Document, doc};
use mongodb::options::{ClientOptions, ReturnDocument, Tls};
use mongodb::{Client, Database};
use serde::Serialize;
use tokio::sync::{Notify, OnceCell};
use tokio::task::JoinHandle;

use crate::documents::{ResolvedLocal, new_id, options_from_document};
use crate::error::{HandlerError, PulseError, Result, configuration};
use crate::event::{PublishedEvent, ReceivedEvent, SubscriptionInfo, data_to_bson};
use crate::indexes::{Collections, create_collections_and_indexes};
use crate::options::{ConnectOptions, ResolvedConnectOptions, Source, SubscribeOptions};
pub(crate) use crate::state::{
    BatchHandler, DiscoveryLease, Handler, HandlerFuture, IN_HANDLER, LocalSubscription, SingleHandler,
    State, lock,
};

pub(crate) struct Inner {
    pub options: ResolvedConnectOptions,
    pub client: Client,
    /// Pulse made the client from a URL: closing shuts it down.
    owns_client: bool,
    pub database: Database,
    pub collections: Collections,
    pub coordinator_id: String,
    pub state: Mutex<State>,
    pub wake: Notify,
    pub running: AtomicBool,
    pub active: AtomicUsize,
    pub drained: Notify,
    pub next_concurrent_claim_at: AtomicI64,
    coordinator: Mutex<Option<JoinHandle<()>>>,
    closed: OnceCell<()>,
    transactions: OnceCell<bool>,
}

impl Inner {
    pub fn state(&self) -> MutexGuard<'_, State> {
        lock(&self.state)
    }

    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::SeqCst)
    }

    pub fn wake_coordinator(&self) {
        self.wake.notify_one();
    }

    pub fn request_discovery(&self) {
        self.state().discovery_request_revision += 1;
        self.wake_coordinator();
    }

    pub fn report_error(&self, error: PulseError) {
        let on_error = self.options.on_error.clone();
        // User error reporting must never stop Pulse workers.
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || on_error(&error)));
    }

    async fn close(&self) {
        self.closed.get_or_init(|| self.close_internal()).await;
    }

    async fn close_internal(&self) {
        self.running.store(false, Ordering::SeqCst);
        self.wake_coordinator();
        let coordinator = lock(&self.coordinator).take();
        if let Some(coordinator) = coordinator {
            let _ = coordinator.await;
        }
        if let Err(error) = self.release_all_discovery_leases().await {
            self.report_error(error);
        }
        loop {
            let drained = self.drained.notified();
            tokio::pin!(drained);
            drained.as_mut().enable();
            if self.active.load(Ordering::SeqCst) == 0 {
                break;
            }
            drained.await;
        }
        if self.owns_client {
            self.client.clone().shutdown().await;
        }
    }

    async fn assert_transactions_supported(&self) -> Result<()> {
        let supported = self
            .transactions
            .get_or_try_init(|| async {
                let hello = self.client.database("admin").run_command(doc! {"hello": 1}).await?;
                Ok::<bool, PulseError>(
                    hello.get_str("setName").is_ok()
                        || hello.get_str("msg") == Ok("isdbgrid")
                        || hello.contains_key("serviceId"),
                )
            })
            .await?;
        if !supported {
            return Err(configuration(
                "subscribeBatch requires MongoDB transactions (replica set, sharded cluster, or Atlas).",
            ));
        }
        Ok(())
    }
}

/// A Pulse client. Cheap to clone; every clone shares the same coordinator, which runs until
/// [`Pulse::close`] (dropping the clones doesn't stop it).
#[derive(Clone)]
pub struct Pulse {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for Pulse {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("Pulse").finish_non_exhaustive()
    }
}

async fn open(source: Source) -> Result<(Client, Database)> {
    match source {
        Source::Database(database) => Ok((database.client().clone(), database)),
        Source::Url { url, database_name, max_pool_size, max_idle_time, tls_ca_file } => {
            let mut options = ClientOptions::parse(&url).await?;
            trust_ca_file(&mut options, tls_ca_file);
            options.app_name = Some("orionrs-pulse".to_string());
            options.max_pool_size = Some(max_pool_size);
            options.min_pool_size = Some(0);
            options.max_idle_time = Some(max_idle_time);
            let name = database_name.or_else(|| options.default_database.clone()).ok_or_else(|| {
                configuration(
                    "databaseName is required when the MongoDB connection string does not include a database.",
                )
            })?;
            let client = Client::with_options(options)?;
            let database = client.database(&name);
            Ok((client, database))
        }
    }
}

/// The CA file of a TLS connection that doesn't set its own.
fn trust_ca_file(options: &mut ClientOptions, ca_file: Option<std::path::PathBuf>) {
    if let Some(Tls::Enabled(tls)) = &mut options.tls
        && tls.ca_file_path.is_none()
    {
        tls.ca_file_path = ca_file;
    }
}

/// Connects, creates the collections and indexes, and starts the coordinator.
pub async fn connect(options: ConnectOptions) -> Result<Pulse> {
    Pulse::connect(options).await
}

impl Pulse {
    /// Connects, creates the collections and indexes, and starts the coordinator.
    pub async fn connect(options: ConnectOptions) -> Result<Self> {
        let resolved = options.resolve()?;
        let owns_client = matches!(options.source, Source::Url { .. });
        let (client, database) = open(options.source).await?;
        let collections = create_collections_and_indexes(&database, &resolved.collection_prefix).await?;
        let inner = Arc::new(Inner {
            options: resolved,
            client,
            owns_client,
            database,
            collections,
            coordinator_id: new_id(),
            state: Mutex::new(State::default()),
            wake: Notify::new(),
            running: AtomicBool::new(true),
            active: AtomicUsize::new(0),
            drained: Notify::new(),
            next_concurrent_claim_at: AtomicI64::new(0),
            coordinator: Mutex::new(None),
            closed: OnceCell::new(),
            transactions: OnceCell::new(),
        });
        let coordinator = tokio::spawn(crate::coordinator::run(inner.clone()));
        *lock(&inner.coordinator) = Some(coordinator);
        Ok(Self { inner })
    }

    pub fn consumer_group(&self) -> &str {
        &self.inner.options.consumer_group
    }

    pub fn collection_prefix(&self) -> &str {
        &self.inner.options.collection_prefix
    }

    /// Publishes an event. Its order comes from a MongoDB timestamp set on write.
    pub async fn publish(&self, topic: &str, data: impl Serialize) -> Result<PublishedEvent> {
        self.publish_with_headers(topic, data, None).await
    }

    pub async fn publish_with_headers(
        &self,
        topic: &str,
        data: impl Serialize,
        headers: Option<HashMap<String, String>>,
    ) -> Result<PublishedEvent> {
        if topic.trim().is_empty() {
            return Err(configuration("topic must be a non-empty string."));
        }
        let options = &self.inner.options;
        let created_at = DateTime::now();
        let expires_at = options
            .event_retention_ms
            .map(|retention| DateTime::from_millis(created_at.timestamp_millis() + retention));
        let id = new_id();
        let data = data_to_bson(&data)?;
        let mut candidate = doc! {
            "_id": &id,
            "topic": topic,
            "data": data.clone(),
            "publisher": &options.consumer_group,
            "createdAt": created_at,
        };
        if let Some(headers) = &headers {
            let headers: Document =
                headers.iter().map(|(key, value)| (key.clone(), Bson::from(value))).collect();
            candidate.insert("headers", headers);
        }
        if let Some(expires_at) = expires_at {
            candidate.insert("expiresAt", expires_at);
        }
        // BSON timestamps include MongoDB's per-second increment and therefore reflect primary
        // write order even when publishers or their clocks race.
        let document = self
            .inner
            .collections
            .events
            .find_one_and_update(
                doc! {"_id": &id, "sequence": {"$exists": false}},
                doc! {"$setOnInsert": candidate, "$currentDate": {"sequence": {"$type": "timestamp"}}},
            )
            .upsert(true)
            .return_document(ReturnDocument::After)
            .await?
            .ok_or_else(|| PulseError::Other(format!("MongoDB did not return published event {id}.")))?;
        Ok(PublishedEvent {
            id: document.id.clone(),
            topic: topic.to_string(),
            data,
            publisher: document.publisher.clone(),
            headers: document.headers_map(),
            created_at: document.created_at,
            expires_at: document.expires_at,
        })
    }

    /// Runs `handler` for every event of `topic`, once per consumer group.
    pub async fn subscribe<F, Fut, E>(
        &self,
        topic: impl Into<String>,
        options: SubscribeOptions,
        handler: F,
    ) -> Result<Subscription>
    where
        F: Fn(ReceivedEvent) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<(), E>> + Send + 'static,
        E: Into<HandlerError>,
    {
        let handler: SingleHandler =
            Arc::new(move |event| handler(event).map(|result| result.map_err(Into::into)).boxed());
        self.subscribe_with_mode(topic.into(), Handler::Single(handler), options, 1).await
    }

    /// Runs `handler` with up to `batch_size` events at a time. The batch is retried and
    /// acknowledged as one unit. Needs MongoDB transactions.
    pub async fn subscribe_batch<F, Fut, E>(
        &self,
        topic: impl Into<String>,
        options: SubscribeOptions,
        batch_size: usize,
        handler: F,
    ) -> Result<Subscription>
    where
        F: Fn(Vec<ReceivedEvent>) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<(), E>> + Send + 'static,
        E: Into<HandlerError>,
    {
        if batch_size == 0 {
            return Err(configuration("batchSize must be a positive integer."));
        }
        self.inner.assert_transactions_supported().await?;
        let handler: BatchHandler =
            Arc::new(move |events| handler(events).map(|result| result.map_err(Into::into)).boxed());
        let batch_size = i64::try_from(batch_size).unwrap_or(i64::MAX);
        self.subscribe_with_mode(topic.into(), Handler::Batch(handler), options, batch_size).await
    }

    async fn subscribe_with_mode(
        &self,
        topic: String,
        handler: Handler,
        options: SubscribeOptions,
        batch_size: i64,
    ) -> Result<Subscription> {
        if topic.trim().is_empty() {
            return Err(configuration("topic must be a non-empty string."));
        }
        let inner = &self.inner;
        let worker_count = inner.options.worker_count;
        let configured_max_concurrency = options.max_concurrency.unwrap_or(worker_count);
        let requested = options.resolve(worker_count, handler.mode(), batch_size)?;
        {
            let mut state = inner.state();
            if state.locals.contains_key(&topic) {
                return Err(configuration(format!("Pulse is already subscribed to topic \"{topic}\".")));
            }
            if !state.subscribing.insert(topic.clone()) {
                return Err(configuration(format!(
                    "Pulse is already creating a subscription for topic \"{topic}\"."
                )));
            }
        }
        let document = inner.get_or_create_subscription(&topic, &requested).await;
        inner.state().subscribing.remove(&topic);
        let document = document?;

        let options = options_from_document(&document, configured_max_concurrency);
        let local = Arc::new(LocalSubscription {
            topic: topic.clone(),
            handler,
            configured_max_concurrency,
            running: AtomicUsize::new(0),
            unsubscribed: AtomicBool::new(false),
            paused_until: AtomicI64::new(0),
            current: Mutex::new(ResolvedLocal { document, options }),
        });
        {
            let mut state = inner.state();
            state.locals.insert(topic, local.clone());
            state.local_revision += 1;
            state.discovery_refresh_at = 0;
        }
        inner.request_discovery();
        Ok(Subscription {
            info: local.info(),
            inner: inner.clone(),
            local,
            unsubscribed: AtomicBool::new(false),
        })
    }

    /// The subscriptions of this process.
    pub fn subscriptions(&self) -> Vec<SubscriptionInfo> {
        self.inner.state().locals.values().map(|local| local.info()).collect()
    }

    /// Stops discovering and claiming, releases the discovery leases and waits for the running
    /// handlers. Called from inside a handler it starts closing and returns right away. A client
    /// Pulse made from a URL ([`ConnectOptions::from_url`]) is shut down too; the client of a
    /// database the service passed ([`ConnectOptions::new`]) is left open.
    pub async fn close(&self) {
        if IN_HANDLER.try_with(|()| ()).is_ok() {
            let inner = self.inner.clone();
            tokio::spawn(async move { inner.close().await });
            return;
        }
        self.inner.close().await;
    }
}

/// A subscription of this process.
pub struct Subscription {
    info: SubscriptionInfo,
    inner: Arc<Inner>,
    local: Arc<LocalSubscription>,
    unsubscribed: AtomicBool,
}

impl std::fmt::Debug for Subscription {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("Subscription").field("info", &self.info).finish_non_exhaustive()
    }
}

impl Subscription {
    pub fn info(&self) -> &SubscriptionInfo {
        &self.info
    }

    /// Stops claiming new deliveries for the topic. Running handlers finish normally.
    pub async fn unsubscribe(&self) {
        if self.unsubscribed.swap(true, Ordering::SeqCst) {
            return;
        }
        self.local.unsubscribed.store(true, Ordering::SeqCst);
        {
            let mut state = self.inner.state();
            if state.locals.get(&self.local.topic).is_some_and(|current| Arc::ptr_eq(current, &self.local)) {
                state.locals.remove(&self.local.topic);
                state.local_revision += 1;
            }
        }
        if let Err(error) = self.inner.release_discovery_lease_for_topic(&self.local.topic).await {
            self.inner.report_error(error);
        }
        self.inner.state().discovery_refresh_at = 0;
        self.inner.wake_coordinator();
    }
}

#[cfg(test)]
mod tests {
    use mongodb::options::{ClientOptions, Tls};

    use super::trust_ca_file;

    #[tokio::test]
    async fn trusts_the_ca_file_on_tls_urls_without_their_own() {
        let ca_file = async |url: &str| {
            let mut options = ClientOptions::parse(url).await.unwrap();
            trust_ca_file(&mut options, Some("/etc/ca.pem".into()));
            match options.tls {
                Some(Tls::Enabled(tls)) => tls.ca_file_path,
                _ => None,
            }
        };
        assert_eq!(ca_file("mongodb://localhost:3003/db?tls=true").await, Some("/etc/ca.pem".into()));
        assert_eq!(ca_file("mongodb://localhost:3003/db?tls=true&tlsCAFile=/own.pem").await, Some("/own.pem".into()));
        assert_eq!(ca_file("mongodb://localhost:3003/db").await, None);
    }
}
