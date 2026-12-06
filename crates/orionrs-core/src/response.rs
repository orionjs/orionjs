//! JSON answers with the content type Express sends.

use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Serialize;

/// `application/json; charset=utf-8`, what `res.json()` sends in Express.
pub const JSON_CONTENT_TYPE: &str = "application/json; charset=utf-8";

/// `value` as JSON with `status`, like `res.status(status).json(value)` in Express. A value
/// that can't be serialized is answered as a 500, like [`axum::Json`].
pub fn json_response<T: Serialize + ?Sized>(status: StatusCode, value: &T) -> Response {
    match serde_json::to_vec(value) {
        Ok(body) => {
            (status, [(header::CONTENT_TYPE, HeaderValue::from_static(JSON_CONTENT_TYPE))], body)
                .into_response()
        }
        Err(error) => {
            tracing::error!(%error, "Unable to serialize a JSON response");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}
