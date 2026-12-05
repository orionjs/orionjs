//! Event consumption: the Rust echoes, and the Orionjs app's echoes that Rust doesn't define,
//! delivered to the app with `echoes.deliver`. Follows the app's manifest as it changes.

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use orionrs_pulse::{Pulse, PulseError, ReceiverMode, SubscribeOptions, Subscription};

use crate::echo::{EventEcho, EventHandler, EventOptions};
use crate::node::{NodeEchoesManifest, NodeEventEcho, NodeHost, deliver};

pub(crate) async fn subscribe_rust_echoes(
    pulse: &Pulse,
    echoes: BTreeMap<String, EventEcho>,
    defaults: &SubscribeOptions,
) -> Result<Vec<Subscription>, PulseError> {
    let mut subscriptions = Vec::new();
    for (topic, echo) in echoes {
        let options = echo.options.apply(defaults);
        let subscription = match echo.handler {
            EventHandler::Single(handler) => {
                pulse.subscribe(topic, options, move |event| handler(event)).await?
            }
            EventHandler::Batch { batch_size, handler } => {
                pulse.subscribe_batch(topic, options, batch_size, move |events| handler(events)).await?
            }
        };
        subscriptions.push(subscription);
    }
    Ok(subscriptions)
}

/// How a Node echo is subscribed. A change means unsubscribing and subscribing again.
#[derive(Clone, Debug, PartialEq)]
struct NodeSubscriptionSpec {
    receiver_mode: ReceiverMode,
    batch_size: usize,
    options: SubscribeOptions,
}

impl NodeSubscriptionSpec {
    /// Like `getSubscribeOptions` in JS: the app's subscription defaults, then the echo's.
    fn new(echo: &NodeEventEcho, defaults: &SubscribeOptions) -> Self {
        let overrides = EventOptions {
            config_version: echo.config_version,
            max_concurrency: echo.max_concurrency,
            attempts_before_dead_letter: echo.attempts_before_dead_letter,
        };
        Self {
            receiver_mode: echo.receiver_mode,
            batch_size: echo.batch_size,
            options: overrides.apply(defaults),
        }
    }
}

/// JS Pulse's default `collectionPrefix`.
const DEFAULT_COLLECTION_PREFIX: &str = "orionjs.pulse";
const RETRY_MIN: Duration = Duration::from_secs(1);
const RETRY_MAX: Duration = Duration::from_secs(30);

pub(crate) struct NodeEvents {
    /// Without Pulse the app's events can't be consumed; the host only warns about them.
    pulse: Option<Pulse>,
    node: Arc<dyn NodeHost>,
    handler_path: String,
    /// Topics with a Rust echo, which wins over the app's.
    rust_topics: HashSet<String>,
    /// Used when the app has no Pulse settings.
    defaults: SubscribeOptions,
    subscriptions: BTreeMap<String, (NodeSubscriptionSpec, Subscription)>,
}

impl NodeEvents {
    pub fn new(
        pulse: Option<Pulse>,
        node: Arc<dyn NodeHost>,
        handler_path: String,
        rust_topics: HashSet<String>,
        defaults: SubscribeOptions,
    ) -> Self {
        Self { pulse, node, handler_path, rust_topics, defaults, subscriptions: BTreeMap::new() }
    }

    /// Follows the app's manifest until the host stops. Subscriptions that fail (a MongoDB
    /// failover, a conflicting configuration) are retried with backoff while the manifest
    /// still declares them.
    pub async fn watch(mut self) {
        let mut manifest = self.node.manifest();
        let mut current: Option<NodeEchoesManifest> = None;
        let mut backoff = RETRY_MIN;
        let mut changed = true;
        loop {
            if changed && let Some(latest) = manifest.borrow_and_update().clone() {
                match latest.service::<NodeEchoesManifest>("echoes") {
                    Ok(echoes) => {
                        let echoes = echoes.unwrap_or_default();
                        self.warn_on_mismatch(&echoes);
                        current = Some(echoes);
                        backoff = RETRY_MIN;
                    }
                    Err(error) => tracing::warn!(%error, "Unable to read the Orionjs echoes manifest"),
                }
            }
            let complete = match &current {
                Some(echoes) => self.sync(echoes).await,
                None => true,
            };
            if complete {
                if manifest.changed().await.is_err() {
                    return;
                }
                changed = true;
                continue;
            }
            tokio::select! {
                result = manifest.changed() => {
                    if result.is_err() {
                        return;
                    }
                    changed = true;
                }
                () = tokio::time::sleep(backoff) => {
                    backoff = (backoff * 2).min(RETRY_MAX);
                    changed = false;
                }
            }
        }
    }

    fn desired(&self, manifest: &NodeEchoesManifest) -> BTreeMap<String, NodeSubscriptionSpec> {
        let defaults = manifest.pulse.as_ref().map_or(&self.defaults, |pulse| &pulse.subscription);
        manifest
            .events
            .iter()
            .filter(|echo| !self.rust_topics.contains(&echo.topic))
            .map(|echo| (echo.topic.clone(), NodeSubscriptionSpec::new(echo, defaults)))
            .collect()
    }

    fn warn_on_mismatch(&self, manifest: &NodeEchoesManifest) {
        if let Some(path) = &manifest.handler_path
            && !manifest.requests.is_empty()
            && path != &self.handler_path
        {
            tracing::warn!(
                node = path,
                host = self.handler_path,
                "The Orionjs app and the host use different echoes request paths; requests the host forwards won't find the app's echoes"
            );
        }
        let (Some(node), Some(pulse)) = (&manifest.pulse, &self.pulse) else { return };
        if let Some(group) = &node.consumer_group
            && group != pulse.consumer_group()
        {
            tracing::warn!(
                node = group,
                host = pulse.consumer_group(),
                "The Orionjs app and the host use different Pulse consumer groups; the host consumes the app's events with its own"
            );
        }
        let node_prefix = node.collection_prefix.as_deref().unwrap_or(DEFAULT_COLLECTION_PREFIX);
        if node_prefix != pulse.collection_prefix() {
            tracing::warn!(
                node = node_prefix,
                host = pulse.collection_prefix(),
                "The Orionjs app and the host use different Pulse collection prefixes, so they are different queues: the app publishes where the host doesn't consume"
            );
        }
    }

    /// Whether every echo the manifest declares is subscribed.
    async fn sync(&mut self, manifest: &NodeEchoesManifest) -> bool {
        let desired = self.desired(manifest);
        if self.pulse.is_none() {
            if !desired.is_empty() {
                let topics: Vec<&String> = desired.keys().collect();
                tracing::warn!(
                    ?topics,
                    "The Orionjs app has event echoes but the host has no Pulse connection; nobody consumes them"
                );
            }
            return true;
        }
        let stale: Vec<String> = self
            .subscriptions
            .iter()
            .filter(|(topic, (spec, _))| desired.get(*topic) != Some(spec))
            .map(|(topic, _)| topic.clone())
            .collect();
        for topic in stale {
            if let Some((_, subscription)) = self.subscriptions.remove(&topic) {
                subscription.unsubscribe().await;
            }
        }
        let mut complete = true;
        for (topic, spec) in desired {
            if self.subscriptions.contains_key(&topic) {
                continue;
            }
            match self.subscribe(&topic, &spec).await {
                Ok(subscription) => {
                    tracing::debug!(topic, "Consuming the Orionjs echo");
                    self.subscriptions.insert(topic, (spec, subscription));
                }
                Err(error) => {
                    tracing::error!(topic, %error, "Unable to consume the Orionjs echo, retrying");
                    complete = false;
                }
            }
        }
        complete
    }

    async fn subscribe(&self, topic: &str, spec: &NodeSubscriptionSpec) -> Result<Subscription, PulseError> {
        let Some(pulse) = &self.pulse else { unreachable!("only called with Pulse") };
        let node = self.node.clone();
        let name = topic.to_string();
        let options = spec.options.clone();
        match spec.receiver_mode {
            ReceiverMode::Single => {
                pulse
                    .subscribe(topic, options, move |event| {
                        let (node, name) = (node.clone(), name.clone());
                        async move { deliver(&*node, &name, vec![event]).await }
                    })
                    .await
            }
            ReceiverMode::Batch => {
                pulse
                    .subscribe_batch(topic, options, spec.batch_size, move |events| {
                        let (node, name) = (node.clone(), name.clone());
                        async move { deliver(&*node, &name, events).await }
                    })
                    .await
            }
        }
    }
}
