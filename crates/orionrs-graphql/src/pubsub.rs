//! The pubsub of subscriptions, like `getPubsub()` in `@orion-js/graphql`: the same channel names
//! (`{name}_{hashObject(params)}`) and payloads (`{[name]: data}`), so Node and Rust replicas
//! publish to each other's clients through Redis.

use std::collections::HashMap;
use std::marker::PhantomData;
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context as TaskContext, Poll};

use futures_util::Stream;
use orionrs_core::{Error, Result};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use tokio::sync::broadcast;

#[cfg(feature = "redis")]
mod redis;

/// Events a slow subscriber can fall behind before it skips the oldest.
const CAPACITY: usize = 1024;

/// Publishes and subscribes the events of subscriptions. In memory (the default, like the
/// `PubSub` of `graphql-subscriptions`), or with the `redis` feature through Redis
/// ([`PubSub::redis`]), compatible with the `RedisPubSub` of `graphql-redis-subscriptions`.
/// Cheap to clone; put it in the schema's data and in whatever publishes.
///
/// ```no_run
/// use async_graphql::{Context, Subscription};
/// use orionrs_graphql::{PubSub, PubSubStream};
///
/// #[derive(Clone, serde::Serialize, serde::Deserialize, async_graphql::SimpleObject)]
/// struct Call {
///     #[graphql(name = "_id")]
///     #[serde(rename = "_id")]
///     id: String,
///     status: String,
/// }
///
/// struct Viewer {
///     roles: Vec<String>,
/// }
///
/// struct Subscriptions;
///
/// #[Subscription]
/// impl Subscriptions {
///     // `createSubscription({params, returns: Call, canSubscribe})` in JS.
///     async fn on_call_update(&self, context: &Context<'_>, channel: String) -> async_graphql::Result<PubSubStream<Call>> {
///         let _ = channel;
///         let can_subscribe = context.data_opt::<Viewer>().is_some_and(|viewer| viewer.roles.iter().any(|role| role == "admin"));
///         if !can_subscribe {
///             return Ok(PubSubStream::closed());
///         }
///         Ok(context.data::<PubSub>()?.subscribe(context).await?)
///     }
/// }
///
/// # async fn run(pubsub: PubSub, call: Call) -> orionrs_core::Result<()> {
/// // `onCallUpdate.publish({channel: 'all'}, call)` in JS.
/// pubsub.publish("onCallUpdate", &serde_json::json!({"channel": "all"}), &call).await?;
/// # Ok(()) }
/// ```
#[derive(Clone, Default)]
pub struct PubSub {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for PubSub {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("PubSub").finish_non_exhaustive()
    }
}

#[derive(Default)]
struct Inner {
    channels: Mutex<HashMap<String, Channel>>,
    #[cfg(feature = "redis")]
    redis: Option<redis::Redis>,
}

struct Channel {
    sender: broadcast::Sender<Arc<Value>>,
    listeners: usize,
}

impl Inner {
    fn channels(&self) -> std::sync::MutexGuard<'_, HashMap<String, Channel>> {
        self.channels.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Sends a payload to the local subscribers of `channel`.
    fn deliver(&self, channel: &str, payload: Arc<Value>) {
        if let Some(channel) = self.channels().get(channel) {
            let _ = channel.sender.send(payload);
        }
    }

    #[cfg(feature = "redis")]
    fn listeners(&self, channel: &str) -> usize {
        self.channels().get(channel).map_or(0, |channel| channel.listeners)
    }
}

/// `getChannelName` of `@orion-js/graphql`: `{name}_{hashObject(params)}`.
pub fn channel_name(name: &str, params: &Value) -> String {
    format!("{name}_{}", orionrs_core::js::hash_object(params))
}

impl PubSub {
    /// Only for the subscribers of this process, like the default `PubSub` of Orionjs.
    pub fn memory() -> Self {
        Self::default()
    }

    /// Publishes `data` to the subscribers of `name` with `params`, like
    /// `subscription.publish(params, data)` in JS. `params` must be what the subscribers sent
    /// as arguments: an argument left out is not the same as `null`.
    pub async fn publish(&self, name: &str, params: &impl Serialize, data: &impl Serialize) -> Result<()> {
        let channel = channel_name(name, &to_json(params, "params")?);
        self.publish_to_channel(&channel, name, data).await
    }

    /// [`PubSub::publish`] on a channel named another way, like the subscriptions of Orionjs
    /// v3 (which hashed the params with `object-hash`). The payload is still `{[name]: data}`.
    #[cfg_attr(not(feature = "redis"), expect(clippy::unused_async, reason = "async with Redis"))]
    pub async fn publish_to_channel(&self, channel: &str, name: &str, data: &impl Serialize) -> Result<()> {
        let data = to_json(data, "data")?;
        let payload = Value::Object([(name.to_string(), data)].into_iter().collect());
        #[cfg(feature = "redis")]
        if let Some(redis) = &self.inner.redis {
            return redis.publish(channel, &payload).await;
        }
        self.inner.deliver(channel, Arc::new(payload));
        Ok(())
    }

    /// The events of the subscription field being resolved: its name and arguments make the
    /// channel, like the `subscribe` of `createSubscription` in JS.
    pub async fn subscribe<T: DeserializeOwned + Send + 'static>(
        &self,
        context: &async_graphql::Context<'_>,
    ) -> Result<PubSubStream<T>> {
        let field = context.field();
        let arguments = field.arguments().map_err(|error| Error::internal(error.message))?;
        let mut params = serde_json::Map::new();
        for (name, value) in arguments {
            let value = value.into_json().map_err(|error| Error::internal(error.to_string()))?;
            params.insert(name.to_string(), value);
        }
        self.subscribe_to(field.name(), &Value::Object(params)).await
    }

    /// The events of `name` with `params`, for a subscription whose channel doesn't come from
    /// its arguments.
    pub async fn subscribe_to<T: DeserializeOwned + Send + 'static>(
        &self,
        name: &str,
        params: &impl Serialize,
    ) -> Result<PubSubStream<T>> {
        let channel = channel_name(name, &to_json(params, "params")?);
        self.subscribe_to_channel(&channel, name).await
    }

    /// The events published on a channel named another way ([`PubSub::publish_to_channel`]),
    /// each the `data` under `name` in its payload.
    #[cfg_attr(not(feature = "redis"), expect(clippy::unused_async, reason = "async with Redis"))]
    pub async fn subscribe_to_channel<T: DeserializeOwned + Send + 'static>(
        &self,
        channel: &str,
        name: &str,
    ) -> Result<PubSubStream<T>> {
        let channel = channel.to_string();
        let receiver = {
            let mut channels = self.inner.channels();
            let entry = channels
                .entry(channel.clone())
                .or_insert_with(|| Channel { sender: broadcast::channel(CAPACITY).0, listeners: 0 });
            entry.listeners += 1;
            entry.sender.subscribe()
        };
        let listener = Listener { inner: self.inner.clone(), channel };
        #[cfg(feature = "redis")]
        if let Some(redis) = &self.inner.redis {
            redis.sync(&listener.channel).await;
        }
        Ok(PubSubStream::open(name.to_string(), receiver, listener))
    }
}

fn to_json(value: &impl Serialize, what: &str) -> Result<Value> {
    serde_json::to_value(value).map_err(|error| Error::internal(format!("Unable to serialize the {what}: {error}")))
}

/// A local subscriber of a channel; the last one to go unsubscribes it.
struct Listener {
    inner: Arc<Inner>,
    channel: String,
}

impl Drop for Listener {
    fn drop(&mut self) {
        {
            let mut channels = self.inner.channels();
            let Some(channel) = channels.get_mut(&self.channel) else { return };
            channel.listeners -= 1;
            if channel.listeners > 0 {
                return;
            }
            channels.remove(&self.channel);
        }
        #[cfg(feature = "redis")]
        if let Some(redis) = &self.inner.redis {
            redis.sync_later(self.channel.clone());
        }
    }
}

type Events<T> = Pin<Box<dyn Stream<Item = T> + Send>>;

/// The events of a subscription, each the `data` of a `publish` decoded as `T`. A payload that
/// doesn't decode is logged and skipped.
pub struct PubSubStream<T> {
    events: Events<T>,
    _listener: Option<Listener>,
    _model: PhantomData<fn() -> T>,
}

impl<T> std::fmt::Debug for PubSubStream<T> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("PubSubStream").finish_non_exhaustive()
    }
}

impl<T: DeserializeOwned + Send + 'static> PubSubStream<T> {
    /// A subscription that ends right away, what JS answers when `canSubscribe` is false.
    pub fn closed() -> Self {
        Self { events: Box::pin(futures_util::stream::empty()), _listener: None, _model: PhantomData }
    }

    fn open(name: String, receiver: broadcast::Receiver<Arc<Value>>, listener: Listener) -> Self {
        let events = futures_util::stream::unfold((receiver, name), |(mut receiver, name)| async move {
            loop {
                match receiver.recv().await {
                    Ok(payload) => {
                        if let Some(event) = decode::<T>(&payload, &name) {
                            return Some((event, (receiver, name)));
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(skipped)) => {
                        tracing::warn!(subscription = name, skipped, "A subscriber fell behind and skipped events");
                    }
                    Err(broadcast::error::RecvError::Closed) => return None,
                }
            }
        });
        Self { events: Box::pin(events), _listener: Some(listener), _model: PhantomData }
    }
}

/// The `data` of a `{[name]: data}` payload.
fn decode<T: DeserializeOwned>(payload: &Value, name: &str) -> Option<T> {
    let data = payload.get(name).cloned().unwrap_or(Value::Null);
    serde_json::from_value(data)
        .inspect_err(|error| tracing::error!(subscription = name, %error, "Unable to decode a subscription event"))
        .ok()
}

impl<T> Stream for PubSubStream<T> {
    type Item = T;

    fn poll_next(mut self: Pin<&mut Self>, context: &mut TaskContext<'_>) -> Poll<Option<T>> {
        self.events.as_mut().poll_next(context)
    }
}
