//! Tests with a stub Orionjs app (the `NodeHost` the host uses to reach it).

mod events;
mod requester;
mod requests;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use axum::body::{Body, to_bytes};
use axum::extract::Request;
use axum::response::{IntoResponse, Json, Response};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use futures_util::FutureExt;
use futures_util::future::BoxFuture;
use orionrs_core::node::{Manifest, NodeError};
use orionrs_pulse::bson::{Bson, Document};
use serde_json::{Value, json};
use tokio::sync::watch;

use crate::node::{DeliverError, DeliverResult, NodeHost};

type Forwarded = Arc<Mutex<Vec<(String, Vec<u8>)>>>;

pub(crate) struct StubNode {
    pub manifest: watch::Sender<Option<Arc<Manifest>>>,
    pub delivered: Mutex<Vec<Value>>,
    pub forwarded: Forwarded,
    pub unavailable_answers: AtomicUsize,
    pub stale_answers: AtomicUsize,
}

/// A base64 BSON event, as canonical Extended JSON.
fn decode_event(event: &Value) -> Value {
    let bytes = BASE64.decode(event.as_str().unwrap()).unwrap();
    let document = Document::from_reader(bytes.as_slice()).unwrap();
    Bson::Document(document).into_canonical_extjson()
}

impl StubNode {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            manifest: watch::channel(None).0,
            delivered: Mutex::default(),
            forwarded: Arc::default(),
            unavailable_answers: AtomicUsize::new(0),
            stale_answers: AtomicUsize::new(0),
        })
    }

    pub fn set_echoes_manifest(&self, version: u64, echoes: &Value) {
        let manifest: Manifest = serde_json::from_value(json!({
            "instanceId": "stub",
            "version": version,
            "services": {"echoes": echoes},
        }))
        .unwrap();
        self.manifest.send_replace(Some(Arc::new(manifest)));
    }

    pub fn delivered(&self) -> Vec<Value> {
        self.delivered.lock().unwrap().clone()
    }
}

impl NodeHost for StubNode {
    fn manifest(&self) -> watch::Receiver<Option<Arc<Manifest>>> {
        self.manifest.subscribe()
    }

    /// Fails events whose params have `fail: true`, like a JS echo that throws.
    /// Records the events as canonical Extended JSON. Answers `Unavailable` (Orionjs is
    /// restarting) to the first two deliveries of events with `unavailable: true`, and "not
    /// started" (the app no longer has the echo) to the first delivery with `stale: true`.
    fn call_deliver(&self, body: Value) -> BoxFuture<'static, Result<DeliverResult, NodeError>> {
        let events: Vec<Value> = body["events"].as_array().unwrap().iter().map(decode_event).collect();
        let body = json!({"topic": body["topic"], "events": events});
        let unavailable = events.iter().any(|event| event["data"]["params"]["unavailable"] == json!(true));
        if unavailable && self.unavailable_answers.fetch_add(1, Ordering::SeqCst) < 2 {
            return async { Err(NodeError::Unavailable) }.boxed();
        }
        let stale = events.iter().any(|event| event["data"]["params"]["stale"] == json!(true));
        if stale && self.stale_answers.fetch_add(1, Ordering::SeqCst) < 1 {
            let error =
                DeliverError { name: "Error".to_string(), message: "no echo".to_string(), stack: None };
            return async { Ok(DeliverResult { ok: false, not_started: true, error: Some(error) }) }.boxed();
        }
        self.delivered.lock().unwrap().push(body);
        let fails = events.iter().any(|event| event["data"]["params"]["fail"] == json!(true));
        let result = if fails {
            DeliverResult {
                ok: false,
                not_started: false,
                error: Some(DeliverError {
                    name: "UserError".to_string(),
                    message: "Payment declined".to_string(),
                    stack: Some("UserError: Payment declined\n    at resolve".to_string()),
                }),
            }
        } else {
            DeliverResult { ok: true, not_started: false, error: None }
        };
        async move { Ok(result) }.boxed()
    }

    fn forward(&self, request: Request) -> BoxFuture<'static, Response> {
        let path = request.uri().path().to_string();
        let (_, body) = request.into_parts();
        let forwarded = self.forwarded.clone();
        async move {
            let bytes = to_bytes(body, usize::MAX).await.unwrap().to_vec();
            forwarded.lock().unwrap().push((path, bytes));
            Json(json!({"result": "\"from node\""})).into_response()
        }
        .boxed()
    }
}

pub(crate) async fn call(router: axum::Router, body: Value) -> (u16, Value) {
    call_raw(router, serde_json::to_vec(&body).unwrap()).await
}

pub(crate) async fn call_raw(router: axum::Router, body: Vec<u8>) -> (u16, Value) {
    use tower::ServiceExt;
    let request = Request::post("/echoes-services")
        .header("content-type", "application/json")
        .body(Body::from(body))
        .unwrap();
    let response = router.oneshot(request).await.unwrap();
    let status = response.status().as_u16();
    let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}
