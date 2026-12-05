//! The Orionjs app side: the `echoes` host service it registers (its manifest and the
//! `echoes.deliver` action) and the requests forwarded to it.

use std::sync::Arc;
use std::time::Duration;

use axum::extract::Request;
use axum::response::Response;
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use futures_util::FutureExt;
use futures_util::future::BoxFuture;
use orionrs_core::node::{Manifest, NodeClient, NodeError};
use orionrs_pulse::bson::{Bson, Document, doc};
use orionrs_pulse::{HandlerError, ReceivedEvent, ReceiverMode, SubscribeOptions};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::watch;

/// The `echoes` service of the Orionjs manifest.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct NodeEchoesManifest {
    pub handler_path: Option<String>,
    #[serde(default)]
    pub requests: Vec<String>,
    #[serde(default)]
    pub events: Vec<NodeEventEcho>,
    pub pulse: Option<NodePulseSettings>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct NodeEventEcho {
    pub topic: String,
    pub receiver_mode: ReceiverMode,
    #[serde(default = "one")]
    pub batch_size: usize,
    pub config_version: Option<i64>,
    pub max_concurrency: Option<usize>,
    pub attempts_before_dead_letter: Option<i64>,
}

fn one() -> usize {
    1
}

/// The app's Pulse settings, without the connection string.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct NodePulseSettings {
    pub consumer_group: Option<String>,
    pub collection_prefix: Option<String>,
    #[serde(default)]
    pub subscription: SubscribeOptions,
}

/// `echoes.deliver` answer.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DeliverResult {
    pub ok: bool,
    /// No echo ran (the app doesn't have one for the topic, e.g. its manifest is newer).
    #[serde(default)]
    pub not_started: bool,
    pub error: Option<DeliverError>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct DeliverError {
    pub name: String,
    pub message: String,
    pub stack: Option<String>,
}

#[derive(Serialize)]
struct DeliverBody<'a> {
    topic: &'a str,
    /// Received events as base64 BSON documents, read with `BSON.deserialize` in JS (like the
    /// MongoDB driver reads documents, so Int64 and `$`-keys arrive as a JS consumer sees them).
    events: Vec<String>,
}

fn event_to_bson(event: ReceivedEvent) -> Result<String, HandlerError> {
    let mut document = doc! {
        "id": event.id,
        "topic": event.topic,
        "data": event.data,
        "createdAt": event.created_at,
        "consumerGroup": event.consumer_group,
        "attempt": i32::try_from(event.attempt).map(Bson::Int32).unwrap_or(Bson::Int64(event.attempt)),
    };
    if let Some(publisher) = event.publisher {
        document.insert("publisher", publisher);
    }
    if let Some(headers) = event.headers {
        let headers: Document = headers.into_iter().map(|(key, value)| (key, Bson::String(value))).collect();
        document.insert("headers", headers);
    }
    if let Some(expires_at) = event.expires_at {
        document.insert("expiresAt", expires_at);
    }
    let mut bytes = Vec::new();
    document.to_writer(&mut bytes).map_err(|error| HandlerError::new("Error", error.to_string()))?;
    Ok(BASE64.encode(bytes))
}

/// What echoes needs from the Orionjs app. [`NodeClient`] in production, a stub in tests.
pub(crate) trait NodeHost: Send + Sync + 'static {
    fn manifest(&self) -> watch::Receiver<Option<Arc<Manifest>>>;
    fn call_deliver(&self, body: Value) -> BoxFuture<'static, Result<DeliverResult, NodeError>>;
    fn forward(&self, request: Request) -> BoxFuture<'static, Response>;
}

impl NodeHost for NodeClient {
    fn manifest(&self) -> watch::Receiver<Option<Arc<Manifest>>> {
        NodeClient::manifest(self)
    }

    fn call_deliver(&self, body: Value) -> BoxFuture<'static, Result<DeliverResult, NodeError>> {
        let client = self.clone();
        async move { client.call("echoes.deliver", &body).await }.boxed()
    }

    fn forward(&self, request: Request) -> BoxFuture<'static, Response> {
        let client = self.clone();
        async move { client.forward(request).await }.boxed()
    }
}

/// How long a topic isn't claimed after Orionjs was unavailable (it is starting or restarting)
/// or didn't have the echo (its manifest changed and the host hasn't resynced yet).
const NODE_UNAVAILABLE_PAUSE: Duration = Duration::from_secs(1);

/// Runs a Node echo for events Rust consumed. Its error is recorded on the delivery, so Pulse
/// retries or dead-letters exactly as it would in JS.
pub(crate) async fn deliver(
    node: &dyn NodeHost,
    topic: &str,
    events: Vec<ReceivedEvent>,
) -> Result<(), HandlerError> {
    let events = events.into_iter().map(event_to_bson).collect::<Result<_, _>>()?;
    let body = DeliverBody { topic, events };
    let body = serde_json::to_value(body).map_err(|error| HandlerError::new("Error", error.to_string()))?;
    match node.call_deliver(body).await {
        Ok(DeliverResult { ok: true, .. }) => Ok(()),
        // Nothing ran: hand the delivery back without using an attempt until the host resyncs.
        Ok(DeliverResult { not_started: true, error, .. }) => {
            let message =
                error.map_or_else(|| "Orionjs did not run the echo".to_string(), |error| error.message);
            Err(HandlerError::not_started(message, NODE_UNAVAILABLE_PAUSE))
        }
        Ok(DeliverResult { error: Some(error), .. }) => {
            let failure = HandlerError::new(error.name, error.message);
            Err(match error.stack {
                Some(stack) => failure.with_stack(stack),
                None => failure,
            })
        }
        Ok(DeliverResult { .. }) => Err(HandlerError::new("Error", "Orionjs could not deliver the event")),
        // Nothing ran: hand the delivery back without using an attempt.
        Err(NodeError::Unavailable) => {
            Err(HandlerError::not_started(NodeError::Unavailable.to_string(), NODE_UNAVAILABLE_PAUSE))
        }
        Err(error) => Err(HandlerError::new("Error", error.to_string())),
    }
}
