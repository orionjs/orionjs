//! The echoes request receiver (`POST /echoes-services`): Rust echoes run here, the rest are
//! forwarded to the Orionjs app. Same body, signature and JSON answers as the JS receiver.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::sync::Arc;

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Json, Response};
use axum::routing::post;
use hmac::{Hmac, Mac};
use orionrs_core::Error;
use serde::Deserialize;
use serde_json::{Value, json};
use sha1::Sha1;

use crate::echo::{RequestFn, error_message};
use crate::js;
use crate::node::NodeHost;

/// The JS receiver's body limit.
const BODY_LIMIT: usize = 10 * 1024 * 1024;

pub(crate) struct RequestsState {
    pub echoes: BTreeMap<String, RequestFn>,
    pub signature: String,
    pub node: Option<Arc<dyn NodeHost>>,
}

#[derive(Deserialize)]
struct EchoesRequest {
    body: RequestBody,
    signature: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RequestBody {
    method: String,
    serialized_params: Option<String>,
}

/// `hex(HMAC-SHA1(password, ""))`. Echoes has always signed an empty payload, so this is
/// what every version of the JS client sends.
#[expect(clippy::expect_used, reason = "HMAC accepts keys of any length")]
pub(crate) fn get_signature(password: &str) -> String {
    let mut mac = Hmac::<Sha1>::new_from_slice(password.as_bytes()).expect("HMAC accepts any key length");
    mac.update(b"");
    mac.finalize().into_bytes().iter().fold(String::with_capacity(40), |mut hex, byte| {
        let _ = write!(hex, "{byte:02x}");
        hex
    })
}

fn signatures_match(expected: &str, received: Option<&str>) -> bool {
    let Some(received) = received else { return false };
    expected.len() == received.len()
        && expected.bytes().zip(received.bytes()).fold(0u8, |diff, (a, b)| diff | (a ^ b)) == 0
}

pub(crate) fn router(path: &str, state: Arc<RequestsState>) -> Router {
    Router::new().route(path, post(receive)).with_state(state)
}

async fn receive(State(state): State<Arc<RequestsState>>, request: Request) -> Response {
    let (parts, body) = request.into_parts();
    let Ok(bytes) = to_bytes(body, BODY_LIMIT).await else {
        return (StatusCode::PAYLOAD_TOO_LARGE, Json(json!({"error": "request entity too large"})))
            .into_response();
    };
    let parsed = serde_json::from_slice::<EchoesRequest>(&bytes).ok();
    let echo = parsed.as_ref().and_then(|request| state.echoes.get(&request.body.method));
    if echo.is_none()
        && let Some(node) = &state.node
    {
        return node.forward(Request::from_parts(parts, Body::from(bytes))).await;
    }
    let Some(request) = parsed else {
        return (StatusCode::BAD_REQUEST, Json(json!({"error": "Invalid echoes request"}))).into_response();
    };
    Json(answer(&state, request, echo.cloned()).await).into_response()
}

async fn answer(state: &RequestsState, request: EchoesRequest, echo: Option<RequestFn>) -> Value {
    if !signatures_match(&state.signature, request.signature.as_deref()) {
        return plain_error("Echoes invalid signature");
    }
    let method = request.body.method;
    let Some(echo) = echo else {
        return plain_error(&format!("Echo named {method} not found in this service"));
    };
    let Ok(params) = request.body.serialized_params.as_deref().map(js::parse).transpose() else {
        return plain_error("Error deserializing echo message");
    };
    match echo(params).await {
        Ok(result) => json!({"result": js::serialize(&result)}),
        Err(error) => error_response(error),
    }
}

fn plain_error(message: &str) -> Value {
    tracing::error!(message, "Error at echo requests handler");
    json!({"error": message, "errorInfo": null, "isValidationError": false, "isUserError": false})
}

/// The JS receiver's error answer for the error a handler threw.
pub(crate) fn error_response(error: Error) -> Value {
    let message = error_message(&error);
    match error {
        Error::User { code, message, extra } => {
            let mut info = json!({"error": code, "message": message});
            if let Some(extra) = extra {
                info["extra"] = extra;
            }
            json!({"error": message, "errorInfo": info, "isValidationError": false, "isUserError": true})
        }
        Error::Validation(errors) => json!({
            "error": message,
            "errorInfo": {
                "error": "validationError",
                "message": "Validation Error",
                "validationErrors": errors,
                "labels": {},
            },
            "isValidationError": true,
            "isUserError": false,
        }),
        Error::Auth(_) | Error::Internal(_) => plain_error(&message),
    }
}
