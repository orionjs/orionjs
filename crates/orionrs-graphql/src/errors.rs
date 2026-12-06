//! Resolver errors with the message and `extensions` that `@orion-js/graphql` sends.

use std::fmt::Write as _;

use async_graphql::{ErrorExtensionValues, ServerError, Value};
use orionrs_core::Error;
use serde_json::json;
use sha1::{Digest, Sha1};

/// What `async-graphql` reports for an execution error: an orionrs [`Error`] passed with `?`
/// keeps it as the source, other errors passed with `?` keep theirs, and errors built with
/// `async_graphql::Error::new` have none.
pub(crate) fn format_resolver_error(error: &mut ServerError) {
    if let Some(orion) = error.source::<Error>() {
        let (message, extensions) = orion_error(orion);
        error.message = message;
        error.extensions = Some(extensions);
    } else if error.source.is_some() {
        let (message, extensions) = internal_error(&error.message);
        error.message = message;
        error.extensions = Some(extensions);
    }
}

/// `errorHandler` of `@orion-js/graphql` for Orionjs errors. Internal errors keep their message
/// in the log, like the HTTP answers of orionrs.
fn orion_error(error: &Error) -> (String, ErrorExtensionValues) {
    let (message, code, is_validation_error, info) = match error {
        Error::User { code, message, extra } => {
            let mut info = json!({"error": code, "message": message});
            if let Some(extra) = extra {
                info["extra"] = extra.clone();
            }
            (message.clone(), code.as_str(), false, info)
        }
        Error::Validation(errors) => {
            let printable: Vec<String> = errors.iter().map(|(key, value)| format!("{key}: {value}")).collect();
            let info = json!({
                "error": "validationError",
                "message": "Validation Error",
                "validationErrors": errors,
                "labels": {},
            });
            (format!("Validation Error: {{{}}}", printable.join(", ")), "validationError", true, info)
        }
        Error::Auth(message) => {
            (message.clone(), "AuthError", false, json!({"error": "AuthError", "message": message}))
        }
        Error::Internal(message) => return internal_error(message),
    };
    let hash = get_error_hash(&message);
    tracing::warn!(code, message, "Error in resolver");
    let mut extensions = ErrorExtensionValues::default();
    extensions.set("isOrionError", true);
    extensions.set("isValidationError", is_validation_error);
    extensions.set("code", code);
    extensions.set("hash", hash);
    extensions.set("info", Value::from_json(info).unwrap_or(Value::Null));
    (message, extensions)
}

/// Any other error: logged, and only its hash reaches the client.
fn internal_error(message: &str) -> (String, ErrorExtensionValues) {
    let hash = get_error_hash(message);
    tracing::error!(hash, message, "Error in resolver");
    let mut extensions = ErrorExtensionValues::default();
    extensions.set("isOrionError", false);
    extensions.set("isValidationError", false);
    extensions.set("code", "INTERNAL_SERVER_ERROR");
    extensions.set("hash", hash);
    ("Internal server error".to_string(), extensions)
}

/// First 10 hex chars of the message's sha1, like the JS error handler.
fn get_error_hash(message: &str) -> String {
    Sha1::digest(message.as_bytes())[..5].iter().fold(String::with_capacity(10), |mut hash, byte| {
        let _ = write!(hash, "{byte:02x}");
        hash
    })
}

#[cfg(test)]
mod tests {
    use super::get_error_hash;

    /// Hashes of the Orionjs error handler.
    #[test]
    fn hashes_like_orionjs() {
        assert_eq!(get_error_hash("Validation Error: {identifier: notUnique}"), "9332227272");
        assert_eq!(
            get_error_hash("Client is not allowed to perform this action [Permission denied. You dont have any role]"),
            "ad055bb945"
        );
    }
}
