use std::collections::BTreeMap;
use std::fmt;

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};
use sha1::{Digest, Sha1};

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Errors with the same HTTP responses as `@orion-js/http`, so clients can't tell
/// whether a route runs in Rust or in Node.
///
/// Any `std::error::Error` converts into [`Error::Internal`] with `?`.
pub enum Error {
    /// `UserError`: 400 `{error: code, message, extra}`.
    User { code: String, message: String, extra: Option<Value> },
    /// `ValidationError`: 400 `{error: 'validationError', message, validationErrors, labels}`.
    Validation(BTreeMap<String, String>),
    /// 401 `{error: 'AuthError', message}`.
    Auth(String),
    /// 500 `{error: 500, message: 'Internal server error', hash}`. The message is only logged.
    Internal(String),
}

impl Error {
    pub fn user(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self::User { code: code.into(), message: message.into(), extra: None }
    }

    pub fn user_with_extra(code: impl Into<String>, message: impl Into<String>, extra: Value) -> Self {
        Self::User { code: code.into(), message: message.into(), extra: Some(extra) }
    }

    pub fn validation<K: Into<String>, V: Into<String>>(errors: impl IntoIterator<Item = (K, V)>) -> Self {
        Self::Validation(errors.into_iter().map(|(key, value)| (key.into(), value.into())).collect())
    }

    pub fn auth(message: impl Into<String>) -> Self {
        Self::Auth(message.into())
    }

    pub fn internal(message: impl Into<String>) -> Self {
        Self::Internal(message.into())
    }
}

impl<E: std::error::Error + Send + Sync + 'static> From<E> for Error {
    fn from(error: E) -> Self {
        Self::Internal(error.to_string())
    }
}

impl fmt::Debug for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, formatter)
    }
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::User { code, message, .. } => write!(formatter, "{code}: {message}"),
            Self::Validation(errors) => write!(formatter, "Validation Error: {errors:?}"),
            Self::Auth(message) => write!(formatter, "AuthError: {message}"),
            Self::Internal(message) => write!(formatter, "{message}"),
        }
    }
}

/// First 10 hex chars of the message's sha1, like the JS error handler.
fn get_error_hash(message: &str) -> String {
    let digest = Sha1::digest(message.as_bytes());
    digest.iter().map(|byte| format!("{byte:02x}")).collect::<String>()[..10].to_string()
}

impl IntoResponse for Error {
    fn into_response(self) -> Response {
        let (status, body) = match self {
            Self::User { code, message, extra } => {
                tracing::error!(code, message, "UserError");
                let mut body = json!({"error": code, "message": message});
                if let Some(extra) = extra {
                    body["extra"] = extra;
                }
                (StatusCode::BAD_REQUEST, body)
            }
            Self::Validation(errors) => (
                StatusCode::BAD_REQUEST,
                json!({
                    "error": "validationError",
                    "message": "Validation Error",
                    "validationErrors": errors,
                    "labels": {},
                }),
            ),
            Self::Auth(message) => {
                (StatusCode::UNAUTHORIZED, json!({"error": "AuthError", "message": message}))
            }
            Self::Internal(message) => {
                let hash = get_error_hash(&message);
                tracing::error!(hash, message, "Internal server error");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    json!({"error": 500, "message": "Internal server error", "hash": hash}),
                )
            }
        };
        (status, Json(body)).into_response()
    }
}
