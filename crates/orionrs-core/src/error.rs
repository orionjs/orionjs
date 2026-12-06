use std::collections::BTreeMap;
use std::fmt::Write as _;

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};
use sha1::{Digest, Sha1};

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Errors with the same HTTP responses as `@orion-js/http`, so clients can't tell
/// whether a route runs in Rust or in Node.
///
/// Other errors don't convert by themselves: map them to the error the client should see, or
/// make them a 500 explicitly with [`ResultExt::internal`].
///
/// Not `#[non_exhaustive]`: these are the error kinds Orionjs clients know, and matching every
/// one is how they map to the JS wire formats.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// `UserError`: 400 `{error: code, message, extra}`.
    #[error("{code}: {message}")]
    User { code: String, message: String, extra: Option<Value> },
    /// `ValidationError`: 400 `{error: 'validationError', message, validationErrors, labels}`.
    #[error("Validation Error: {0:?}")]
    Validation(BTreeMap<String, String>),
    /// 401 `{error: 'AuthError', message}`.
    #[error("AuthError: {0}")]
    Auth(String),
    /// 500 `{error: 500, message: 'Internal server error', hash}`. The message is only logged.
    #[error("{0}")]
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

/// Makes any error an [`Error::Internal`] (a 500 for clients) explicitly:
/// `examples.find_one(filter).await.internal()?`. An orionrs [`Error`] stays as it is, so a
/// user error is still a 400.
pub trait ResultExt<T> {
    fn internal(self) -> Result<T>;
}

impl<T, E: std::error::Error + 'static> ResultExt<T> for std::result::Result<T, E> {
    fn internal(self) -> Result<T> {
        self.map_err(|error| {
            let error: Box<dyn std::error::Error> = Box::new(error);
            match error.downcast::<Error>() {
                Ok(error) => *error,
                Err(error) => Error::Internal(error.to_string()),
            }
        })
    }
}

/// First 10 hex chars of the message's sha1, like the JS error handler.
fn get_error_hash(message: &str) -> String {
    let digest = Sha1::digest(message.as_bytes());
    digest[..5].iter().fold(String::with_capacity(10), |mut hash, byte| {
        let _ = write!(hash, "{byte:02x}");
        hash
    })
}

impl Error {
    /// The status and JSON body clients get, like `@orion-js/http`, logging the error as
    /// [`IntoResponse`] does. Internal messages stay in the log: the body only has their hash.
    /// Use it to answer the same error over another protocol, such as GraphQL.
    pub fn into_status_and_body(self) -> (StatusCode, Value) {
        match self {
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
        }
    }
}

impl IntoResponse for Error {
    fn into_response(self) -> Response {
        let (status, body) = self.into_status_and_body();
        crate::json_response(status, &body)
    }
}

#[cfg(test)]
mod tests {
    use super::{Error, ResultExt};

    #[test]
    fn internal_keeps_orionrs_errors() {
        let user: Result<(), Error> = Err(Error::user("notFound", "Not found"));
        assert!(matches!(user.internal(), Err(Error::User { .. })));

        let io: Result<(), std::io::Error> = Err(std::io::Error::other("disk"));
        assert!(matches!(io.internal(), Err(Error::Internal(message)) if message == "disk"));
    }

    #[test]
    fn keeps_internal_messages_out_of_the_body() {
        let (status, body) = Error::internal("password=hunter2").into_status_and_body();
        assert_eq!(status, axum::http::StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(body["message"], "Internal server error");
        assert!(!body.to_string().contains("hunter2"));
    }

    #[test]
    fn answers_json_like_express() {
        use axum::response::IntoResponse;
        let response = Error::user("notFound", "Not found").into_response();
        assert_eq!(response.headers()["content-type"], "application/json; charset=utf-8");
    }
}
