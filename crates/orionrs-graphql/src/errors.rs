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

/// A resolver's error as `formatError` of `@orion-js/graphql` 2 and 3 answers it: an Orionjs
/// error is replaced by its `getInfo()`, and any other error by the `UserError` that its
/// `errorHandler` throws instead, `{error: 'INTERNAL_SERVER_ERROR', message: 'Internal server
/// error', extra: {hash}}`. `None` for errors built with `async_graphql::Error::new`, which
/// keep Apollo's shape.
pub(crate) fn orion_v2_error(error: &ServerError) -> Option<serde_json::Value> {
    let orion = error.source::<Error>();
    if let Some(mut info) = orion.and_then(Error::info) {
        // v4 added the labels of the fields.
        if let Some(fields) = info.as_object_mut() {
            fields.remove("labels");
        }
        return Some(info);
    }
    let message = match orion {
        Some(orion) => orion.message(),
        None if error.source.is_some() => error.message.clone(),
        None => return None,
    };
    let hash = get_error_hash(&message);
    Some(json!({"error": "INTERNAL_SERVER_ERROR", "message": "Internal server error", "extra": {"hash": hash}}))
}

/// Logs a resolver's error like `errorHandler` of `@orion-js/graphql`:
/// `Error in resolver "name" ` (`of model "Model"` for a field of a type) as the message, and the
/// error's `code` (or `hash`), text (`error`) and `resolver` as fields, so log alarms that look
/// for a resolver keep working. Not `message`: the JSON logs take it as the message. Errors built with `async_graphql::Error::new` aren't
/// logged, as before.
pub(crate) fn log_resolver_error(error: &ServerError, resolver: &str, model: Option<&str>) {
    let of_model = model.map(|model| format!("of model \"{model}\"")).unwrap_or_default();
    if let Some(orion) = error.source::<Error>()
        && let (Some(code), Some(_)) = (orion.code(), orion.info())
    {
        let message = orion.message();
        tracing::warn!(code, error = message, resolver, "Error in resolver \"{resolver}\" {of_model}");
    } else if let Some(orion) = error.source::<Error>() {
        let message = orion.message();
        let hash = get_error_hash(&message);
        tracing::error!(hash, error = message, resolver, "Error in resolver \"{resolver}\" {of_model}");
    } else if error.source.is_some() {
        let hash = get_error_hash(&error.message);
        tracing::error!(hash, error = error.message, resolver, "Error in resolver \"{resolver}\" {of_model}");
    }
}

/// `errorHandler` of `@orion-js/graphql` for Orionjs errors. Internal errors keep their message
/// in the log, like the HTTP answers of orionrs.
fn orion_error(error: &Error) -> (String, ErrorExtensionValues) {
    let (Some(code), Some(info)) = (error.code(), error.info()) else {
        return internal_error(&error.message());
    };
    let message = error.message();
    let hash = get_error_hash(&message);
    let mut extensions = ErrorExtensionValues::default();
    extensions.set("isOrionError", true);
    extensions.set("isValidationError", matches!(error, Error::Validation { .. }));
    extensions.set("code", code);
    extensions.set("hash", hash);
    extensions.set("info", Value::from_json(info).unwrap_or(Value::Null));
    (message, extensions)
}

/// Any other error: logged, and only its hash reaches the client.
fn internal_error(message: &str) -> (String, ErrorExtensionValues) {
    let hash = get_error_hash(message);
    let mut extensions = ErrorExtensionValues::default();
    extensions.set("isOrionError", false);
    extensions.set("isValidationError", false);
    extensions.set("code", "INTERNAL_SERVER_ERROR");
    extensions.set("hash", hash);
    ("Internal server error".to_string(), extensions)
}

/// First 10 hex chars of the message's sha1, like the JS error handler.
pub(crate) fn get_error_hash(message: &str) -> String {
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
