//! Unit tests of echoes.

mod events;
mod protobuf;
mod registry;
mod requester;
mod requests;

use axum::body::{Body, to_bytes};
use axum::extract::Request;
use serde_json::Value;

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
