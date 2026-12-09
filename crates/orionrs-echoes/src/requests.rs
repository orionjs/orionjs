//! The echoes request receiver (`POST /echoes-services`). Same body, signature and JSON answers
//! as the JS receiver.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::sync::Arc;

use axum::Router;
use axum::body::to_bytes;
use axum::extract::{Request, State};
use axum::http::header::CONTENT_TYPE;
use axum::http::{HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use hmac::{Hmac, Mac};
use http_body_util::LengthLimitError;
use orionrs_core::{Error, json_response};
use serde_json::{Value, json};
use sha1::Sha1;

use crate::echo::RequestFn;
use crate::js;

/// The JS receiver's body limit.
const BODY_LIMIT: usize = 10 * 1024 * 1024;

pub(crate) struct RequestsState {
    pub echoes: BTreeMap<String, RequestFn>,
    pub signature: String,
}

/// The fields of a request body. Read loosely, like the JS receiver, which checks the signature
/// before looking at the rest.
struct EchoesRequest<'a> {
    method: Option<&'a str>,
    serialized_params: Option<&'a Value>,
    signature: Option<&'a str>,
}

impl<'a> EchoesRequest<'a> {
    fn read(value: &'a Value) -> Self {
        let body = value.get("body");
        let text = |value: Option<&'a Value>| value.and_then(Value::as_str);
        Self {
            method: text(body.and_then(|body| body.get("method"))),
            serialized_params: body.and_then(|body| body.get("serializedParams")),
            signature: text(value.get("signature")),
        }
    }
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
    let bytes = match to_bytes(request.into_body(), BODY_LIMIT).await {
        Ok(bytes) => bytes,
        Err(error) if is_too_large(&error) => {
            return json_response(StatusCode::PAYLOAD_TOO_LARGE, &json!({"error": "request entity too large"}));
        }
        Err(_) => return json_response(StatusCode::BAD_REQUEST, &json!({"error": "Invalid echoes request"})),
    };
    let parsed = serde_json::from_slice::<Value>(&bytes).ok();
    let request = parsed.as_ref().map(EchoesRequest::read);
    let echo = request.as_ref().and_then(|request| state.echoes.get(request.method?));
    let Some(request) = request else {
        return json_response(StatusCode::BAD_REQUEST, &json!({"error": "Invalid echoes request"}));
    };
    match answer(&state, &request, echo.cloned()).await {
        Ok(body) => (StatusCode::OK, [(CONTENT_TYPE, HeaderValue::from_static(JSON_CONTENT_TYPE))], body).into_response(),
        Err(error) => json_response(StatusCode::OK, &error),
    }
}

/// Over the limit, rather than a body that failed to arrive.
fn is_too_large(error: &axum::Error) -> bool {
    let error: &(dyn std::error::Error + 'static) = error;
    std::iter::successors(Some(error), |error| error.source()).any(<dyn std::error::Error>::is::<LengthLimitError>)
}

const JSON_CONTENT_TYPE: &str = "application/json; charset=utf-8";

/// The JSON body of the answer, written by the echo, or the error answer.
async fn answer(state: &RequestsState, request: &EchoesRequest<'_>, echo: Option<RequestFn>) -> Result<String, Value> {
    if !signatures_match(&state.signature, request.signature) {
        return Err(plain_error("Echoes invalid signature"));
    }
    let Some(echo) = echo else {
        let method = request.method.unwrap_or("undefined");
        return Err(plain_error(&format!("Echo named {method} not found in this service")));
    };
    let params = match request.serialized_params {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(serialized)) => js::parse(serialized).map(Some).map_err(drop),
        Some(_) => Err(()),
    };
    let Ok(params) = params else {
        return Err(plain_error("Error deserializing echo message"));
    };
    echo(params).await.map_err(|error| error_response(&error))
}

fn plain_error(message: &str) -> Value {
    tracing::error!(message, "Error at echo requests handler");
    json!({"error": message, "errorInfo": null, "isValidationError": false, "isUserError": false})
}

/// The JS receiver's error answer for the error a handler threw.
pub(crate) fn error_response(error: &Error) -> Value {
    let message = error.message();
    if matches!(error, Error::Auth(_) | Error::Internal(_)) {
        return plain_error(&message);
    }
    json!({
        "error": message,
        "errorInfo": error.info(),
        "isValidationError": matches!(error, Error::Validation { .. }),
        "isUserError": matches!(error, Error::User { .. }),
    })
}
