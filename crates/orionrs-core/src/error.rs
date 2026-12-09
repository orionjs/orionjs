use std::fmt::Write as _;

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};
use sha1::{Digest, Sha1};

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Errors with the same HTTP responses as `@orion-js/http`, so clients of an Orionjs app keep
/// working.
///
/// Other errors don't convert by themselves: map them to the error the client should see, or
/// make them a 500 explicitly with [`ResultExt::internal`].
///
/// Not `#[non_exhaustive]`: these are the error kinds Orionjs clients know, and matching every
/// one is how they map to the JS wire formats.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum Error {
    /// `UserError`: 400 `{error: code, message, extra}`.
    #[error("{code}: {message}")]
    User { code: String, message: String, extra: Option<Value> },
    /// `ValidationError`: 400 `{error: 'validationError', message, validationErrors, labels}`.
    /// Keys stay in the order they were added, like the JS object: it shows in the message and
    /// its hash. `labels` has the labels of the keys with errors.
    #[error("{}", validation_message(errors))]
    Validation { errors: Vec<(String, ValidationCode)>, labels: Vec<(String, String)> },
    /// `PermissionsError`: 400 `{error: 'PermissionsError', message, type}`.
    #[error("{message}")]
    Permissions { kind: String, message: String },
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

    pub fn validation<K: Into<String>, V: Into<ValidationCode>>(errors: impl IntoIterator<Item = (K, V)>) -> Self {
        Self::validation_with_labels(errors, Vec::<(String, String)>::new())
    }

    /// A validation error with the labels of its fields (`{url: "URL a donde apunta"}`), which
    /// forms show. Like JS, only the (non-empty) labels of keys with errors are kept, in the
    /// order of the errors.
    pub fn validation_with_labels<K: Into<String>, V: Into<ValidationCode>, L: Into<String>, T: Into<String>>(
        errors: impl IntoIterator<Item = (K, V)>,
        labels: impl IntoIterator<Item = (L, T)>,
    ) -> Self {
        let errors: Vec<(String, ValidationCode)> = errors.into_iter().map(|(key, value)| (key.into(), value.into())).collect();
        let labels: Vec<(String, String)> = labels.into_iter().map(|(key, label)| (key.into(), label.into())).collect();
        let labels = errors
            .iter()
            .filter_map(|(key, _)| {
                let (_, label) = labels.iter().rfind(|(label_key, _)| label_key == key)?;
                (!label.is_empty()).then(|| (key.clone(), label.clone()))
            })
            .collect();
        Self::Validation { errors, labels }
    }

    /// `error.prependKey(prefix)` of a `ValidationError`: puts `prefix.` before each key and
    /// label, for errors of a nested input (`updates.name`) that a form shows on its field.
    /// Other errors stay as they are.
    #[must_use]
    pub fn prepend_key(self, prefix: &str) -> Self {
        match self {
            Self::Validation { errors, labels } => Self::Validation {
                errors: errors.into_iter().map(|(key, code)| (format!("{prefix}.{key}"), code)).collect(),
                labels: labels.into_iter().map(|(key, label)| (format!("{prefix}.{key}"), label)).collect(),
            },
            error => error,
        }
    }

    /// `new PermissionsError(kind)`: `Client is not allowed to perform this action [kind]`.
    pub fn permissions(kind: impl Into<String>) -> Self {
        let kind = kind.into();
        let message = format!("Client is not allowed to perform this action [{kind}]");
        Self::Permissions { kind, message }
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

/// The error of a key in an [`Error::Validation`]: almost always a code like `required`.
///
/// JS validators may return other values, which the message prints with `String(value)` and
/// the info sends as JSON: a returned `new Error('Too far')` prints `Error: Too far` and is sent
/// as `{}`. [`ValidationCode::error`] and [`ValidationCode::with_value`] make those.
#[derive(Debug, Clone, PartialEq)]
pub struct ValidationCode {
    text: String,
    value: Value,
}

impl ValidationCode {
    pub fn new(code: impl Into<String>) -> Self {
        let text = code.into();
        Self { value: Value::String(text.clone()), text }
    }

    /// A code that prints as `text` in the message and is sent as `value` in the info.
    pub fn with_value(text: impl Into<String>, value: Value) -> Self {
        Self { text: text.into(), value }
    }

    /// What a JS validator that returns `new Error(message)` reports: `Error: message`, sent as
    /// `{}` (an `Error` has no enumerable properties for `JSON.stringify`).
    pub fn error(message: impl std::fmt::Display) -> Self {
        Self { text: format!("Error: {message}"), value: Value::Object(serde_json::Map::new()) }
    }

    /// The code as the message prints it.
    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// The code as clients receive it in `validationErrors`.
    pub fn value(&self) -> &Value {
        &self.value
    }
}

impl From<&str> for ValidationCode {
    fn from(code: &str) -> Self {
        Self::new(code)
    }
}

impl From<String> for ValidationCode {
    fn from(code: String) -> Self {
        Self::new(code)
    }
}

impl std::fmt::Display for ValidationCode {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.text)
    }
}

impl PartialEq<str> for ValidationCode {
    fn eq(&self, other: &str) -> bool {
        self.text == other
    }
}

impl PartialEq<&str> for ValidationCode {
    fn eq(&self, other: &&str) -> bool {
        self.text == *other
    }
}

/// `Validation Error: {name: required, mutation: required}`, the JS `ValidationError` message.
fn validation_message(errors: &[(String, ValidationCode)]) -> String {
    let printable: Vec<String> = errors.iter().map(|(key, code)| format!("{key}: {code}")).collect();
    format!("Validation Error: {{{}}}", printable.join(", "))
}

fn ordered_object<'a>(entries: impl IntoIterator<Item = (&'a String, Value)>) -> Value {
    Value::Object(entries.into_iter().map(|(key, value)| (key.clone(), value)).collect())
}

impl Error {
    /// The JS `error.message`.
    pub fn message(&self) -> String {
        match self {
            Self::User { message, .. } | Self::Permissions { message, .. } | Self::Auth(message) | Self::Internal(message) => {
                message.clone()
            }
            Self::Validation { errors, .. } => validation_message(errors),
        }
    }

    /// The JS `error.code`: `validationError`, `PermissionsError`, `AuthError`, or the user
    /// error's code. `None` for internal errors.
    pub fn code(&self) -> Option<&str> {
        match self {
            Self::User { code, .. } => Some(code),
            Self::Validation { .. } => Some("validationError"),
            Self::Permissions { .. } => Some("PermissionsError"),
            Self::Auth(_) => Some("AuthError"),
            Self::Internal(_) => None,
        }
    }

    /// The JS `error.getInfo()` that clients receive. `None` for internal errors, which have no
    /// info to send.
    pub fn info(&self) -> Option<Value> {
        Some(match self {
            Self::User { code, message, extra } => {
                let mut info = json!({"error": code, "message": message});
                if let Some(extra) = extra {
                    info["extra"] = extra.clone();
                }
                info
            }
            Self::Validation { errors, labels } => json!({
                "error": "validationError",
                "message": "Validation Error",
                "validationErrors": ordered_object(errors.iter().map(|(key, code)| (key, code.value.clone()))),
                "labels": ordered_object(labels.iter().map(|(key, label)| (key, Value::String(label.clone())))),
            }),
            Self::Permissions { kind, message } => {
                json!({"error": "PermissionsError", "message": message, "type": kind})
            }
            Self::Auth(message) => json!({"error": "AuthError", "message": message}),
            Self::Internal(_) => return None,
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
        if let Self::Internal(message) = &self {
            let hash = get_error_hash(message);
            tracing::error!(hash, message, "Internal server error");
            let body = json!({"error": 500, "message": "Internal server error", "hash": hash});
            return (StatusCode::INTERNAL_SERVER_ERROR, body);
        }
        let body = self.info().unwrap_or_default();
        match self {
            Self::Auth(_) => (StatusCode::UNAUTHORIZED, body),
            Self::User { code, message, .. } => {
                tracing::error!(code, message, "UserError");
                (StatusCode::BAD_REQUEST, body)
            }
            _ => (StatusCode::BAD_REQUEST, body),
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
    use super::{Error, ResultExt, ValidationCode};

    /// `prependKey` of a JS `ValidationError`.
    #[test]
    fn prepends_keys_and_labels_like_js() {
        let error = Error::validation_with_labels([("name", "required")], [("name", "Name")]).prepend_key("updates");
        assert_eq!(error.message(), "Validation Error: {updates.name: required}");
        let info = error.info().unwrap();
        assert_eq!(info["validationErrors"], serde_json::json!({"updates.name": "required"}));
        assert_eq!(info["labels"], serde_json::json!({"updates.name": "Name"}));
        assert_eq!(Error::user("notFound", "Not found").prepend_key("updates").code(), Some("notFound"));
    }

    #[test]
    fn prints_and_sends_non_string_codes_like_js() {
        let error = Error::validation([("name", ValidationCode::error("Too long")), ("age", ValidationCode::with_value("12", serde_json::json!(12)))]);
        assert_eq!(error.message(), "Validation Error: {name: Error: Too long, age: 12}");
        assert_eq!(error.info().unwrap()["validationErrors"], serde_json::json!({"name": {}, "age": 12}));
        let code = ValidationCode::from(String::from("required"));
        assert!(code == "required");
        assert_eq!(code.as_str(), "required");
    }

    #[test]
    fn clones_and_compares() {
        let error = Error::validation_with_labels([("name", "required")], [("name", "Name")]);
        assert_eq!(error.clone(), error);
        assert_ne!(Error::user("notFound", "Not found"), Error::user("notFound", "Gone"));
    }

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

    #[test]
    fn answers_validation_and_permissions_errors_like_orionjs() {
        let error = Error::validation_with_labels([("name", "required"), ("mutation", "required")], [("name", "Name"), ("other", "Other")]);
        assert_eq!(error.message(), "Validation Error: {name: required, mutation: required}");
        let (status, body) = error.into_status_and_body();
        assert_eq!(status, axum::http::StatusCode::BAD_REQUEST);
        assert_eq!(
            body.to_string(),
            r#"{"error":"validationError","message":"Validation Error","validationErrors":{"name":"required","mutation":"required"},"labels":{"name":"Name"}}"#
        );

        let error = Error::validation_with_labels([("b", "required"), ("a", "required")], [("a", "A"), ("b", ""), ("c", "C")]);
        assert_eq!(error.info().unwrap()["labels"].to_string(), r#"{"a":"A"}"#);
        let error = Error::validation_with_labels([("b", "required"), ("a", "required")], [("a", "A"), ("b", "B")]);
        assert_eq!(error.info().unwrap()["labels"].to_string(), r#"{"b":"B","a":"A"}"#);

        let (status, body) = Error::permissions("read").into_status_and_body();
        assert_eq!(status, axum::http::StatusCode::BAD_REQUEST);
        assert_eq!(
            body,
            serde_json::json!({"error": "PermissionsError", "message": "Client is not allowed to perform this action [read]", "type": "read"})
        );
    }
}
