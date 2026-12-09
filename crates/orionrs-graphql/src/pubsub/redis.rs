//! The Redis transport of [`PubSub`], compatible with `RedisPubSub` of
//! `graphql-redis-subscriptions`: `PUBLISH {channel} JSON.stringify(payload)`, read back with
//! `JSON.parse`.

use std::collections::HashSet;
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use futures_util::StreamExt;
use orionrs_core::{Error, Result};
use redis::aio::{ConnectionManager, PubSubSink};
use serde_json::Value;
use tokio::sync::{mpsc, oneshot};

use super::{Inner, PubSub};

const RECONNECT_DELAY: Duration = Duration::from_secs(1);

pub(super) struct Redis {
    publisher: ConnectionManager,
    commands: mpsc::UnboundedSender<Sync>,
}

/// Makes Redis subscribe `channel` exactly while it has local listeners.
struct Sync {
    channel: String,
    done: Option<oneshot::Sender<()>>,
}

impl Redis {
    pub(super) async fn publish(&self, channel: &str, payload: &Value) -> Result<()> {
        let mut connection = self.publisher.clone();
        redis::cmd("PUBLISH")
            .arg(channel)
            .arg(payload.to_string())
            .query_async::<i64>(&mut connection)
            .await
            .map_err(|error| Error::internal(format!("Unable to publish to Redis: {error}")))?;
        Ok(())
    }

    /// Subscribes or unsubscribes `channel` and waits for it, so no event published after a
    /// subscribe returns is missed. While Redis is down it returns right away; the channel is
    /// subscribed when it reconnects.
    pub(super) async fn sync(&self, channel: &str) {
        let (done, synced) = oneshot::channel();
        if self.commands.send(Sync { channel: channel.to_string(), done: Some(done) }).is_ok() {
            let _ = synced.await;
        }
    }

    pub(super) fn sync_later(&self, channel: String) {
        let _ = self.commands.send(Sync { channel, done: None });
    }
}

impl PubSub {
    /// Publishes and subscribes through Redis at `url` (`redis://...`), like
    /// `new RedisPubSub({connection: url})` in JS, so the events of any replica, Node or Rust,
    /// reach the subscribers of all of them. Reconnects by itself. Must run inside a tokio
    /// runtime.
    pub async fn redis(url: &str) -> Result<Self> {
        let client = redis::Client::open(url).map_err(|error| Error::internal(format!("Invalid Redis url: {error}")))?;
        let publisher = ConnectionManager::new(client.clone())
            .await
            .map_err(|error| Error::internal(format!("Unable to connect to Redis: {error}")))?;
        let (commands, receiver) = mpsc::unbounded_channel();
        let redis = Redis { publisher, commands };
        let inner = Arc::new(Inner { channels: Mutex::default(), redis: Some(redis) });
        tokio::spawn(subscribe_loop(client, Arc::downgrade(&inner), receiver));
        Ok(Self { inner })
    }
}

/// The connection that receives the events, reconnecting until the pubsub is dropped.
async fn subscribe_loop(client: redis::Client, inner: Weak<Inner>, mut commands: mpsc::UnboundedReceiver<Sync>) {
    loop {
        match client.get_async_pubsub().await {
            Ok(connection) => {
                let (sink, messages) = connection.split();
                if !serve(sink, messages, &inner, &mut commands).await {
                    return;
                }
                tracing::warn!("Lost the Redis connection of subscriptions; reconnecting");
            }
            Err(error) => {
                tracing::warn!(%error, "Unable to connect to Redis for subscriptions; retrying");
                release_pending(&mut commands);
            }
        }
        if inner.strong_count() == 0 {
            return;
        }
        tokio::time::sleep(RECONNECT_DELAY).await;
    }
}

/// Nothing to subscribe on yet: lets every waiting subscriber go on. Takes all the pending
/// commands, also the `sync_later` ones without `done`.
fn release_pending(commands: &mut mpsc::UnboundedReceiver<Sync>) {
    while let Ok(Sync { done, .. }) = commands.try_recv() {
        if let Some(done) = done {
            let _ = done.send(());
        }
    }
}

/// Serves one connection. `false` once the pubsub is gone, `true` to reconnect.
async fn serve(
    mut sink: PubSubSink,
    mut messages: redis::aio::PubSubStream,
    inner: &Weak<Inner>,
    commands: &mut mpsc::UnboundedReceiver<Sync>,
) -> bool {
    let Some(channels) = inner.upgrade().map(|inner| inner.channels().keys().cloned().collect::<Vec<_>>()) else {
        return false;
    };
    let mut subscribed = HashSet::new();
    for channel in channels {
        if sink.subscribe(&channel).await.is_err() {
            return true;
        }
        subscribed.insert(channel);
    }
    loop {
        tokio::select! {
            message = messages.next() => {
                let Some(message) = message else { return true };
                let Some(inner) = inner.upgrade() else { return false };
                match serde_json::from_slice::<Value>(message.get_payload_bytes()) {
                    Ok(payload) => inner.deliver(message.get_channel_name(), Arc::new(payload)),
                    Err(error) => tracing::warn!(%error, channel = message.get_channel_name(), "Invalid subscription event in Redis"),
                }
            }
            command = commands.recv() => {
                let Some(Sync { channel, done }) = command else { return false };
                let Some(wanted) = inner.upgrade().map(|inner| inner.listeners(&channel) > 0) else { return false };
                let result = match (wanted, subscribed.contains(&channel)) {
                    (true, false) => sink.subscribe(&channel).await.map(|()| subscribed.insert(channel)),
                    (false, true) => sink.unsubscribe(&channel).await.map(|()| subscribed.remove(&channel)),
                    _ => Ok(true),
                };
                if let Some(done) = done {
                    let _ = done.send(());
                }
                if result.is_err() {
                    return true;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_pending_answers_the_syncs_after_a_sync_later() {
        let (commands, mut receiver) = mpsc::unbounded_channel();
        let (first, mut first_synced) = oneshot::channel();
        let (second, mut second_synced) = oneshot::channel();
        commands.send(Sync { channel: "a".to_string(), done: Some(first) }).unwrap();
        commands.send(Sync { channel: "b".to_string(), done: None }).unwrap();
        commands.send(Sync { channel: "c".to_string(), done: Some(second) }).unwrap();

        release_pending(&mut receiver);

        assert!(first_synced.try_recv().is_ok());
        assert!(second_synced.try_recv().is_ok());
        assert!(receiver.try_recv().is_err());
    }
}
