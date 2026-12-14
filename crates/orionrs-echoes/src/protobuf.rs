//! Binary Protocol Buffers wire format for echoes requests and Pulse events.
//!
//! Uses `Content-Type: application/x-protobuf` (also accepting `application/protobuf`) on
//! `POST /echoes-services` with a compact `prost` envelope carrying the same HMAC-SHA1 signature
//! and error metadata as the legacy JSON protocol, and stores Pulse event payloads as BSON binary
//! with a `content-type: application/x-protobuf` header.

use std::collections::HashMap;

use orionrs_core::Error;
use orionrs_pulse::ReceivedEvent;
use prost::{Message, Oneof};

/// Canonical media type for binary Protobuf echoes requests, responses, and event headers.
pub(crate) const CONTENT_TYPE: &str = "application/x-protobuf";

const CONTENT_TYPE_HEADER: &str = "content-type";

/// Binary envelope for `POST /echoes-services` requests with `Content-Type: application/x-protobuf`.
#[derive(Clone, PartialEq, Message)]
pub(crate) struct ProtoRequest {
    #[prost(string, tag = "1")]
    pub method: String,
    #[prost(string, tag = "2")]
    pub service: String,
    #[prost(bytes = "vec", tag = "3")]
    pub params: Vec<u8>,
    #[prost(int64, tag = "4")]
    pub date_ms: i64,
    #[prost(string, tag = "5")]
    pub signature: String,
}

/// Binary envelope for `POST /echoes-services` responses with `Content-Type: application/x-protobuf`.
#[derive(Clone, PartialEq, Message)]
pub(crate) struct ProtoResponse {
    #[prost(oneof = "ProtoPayload", tags = "1, 2")]
    pub payload: Option<ProtoPayload>,
}

/// Response payload: either the encoded response message bytes or a structured error.
/// Using a `oneof` preserves empty (0-byte) proto3 messages as a valid `Result(vec![])`.
#[derive(Clone, PartialEq, Oneof)]
pub(crate) enum ProtoPayload {
    #[prost(bytes, tag = "1")]
    Result(Vec<u8>),
    #[prost(message, tag = "2")]
    Error(ProtoError),
}

/// Structured error carried inside [`ProtoResponse`], preserving `UserError` and `ValidationError`
/// metadata identically to the JSON protocol.
#[derive(Clone, PartialEq, Message)]
pub(crate) struct ProtoError {
    #[prost(string, tag = "1")]
    pub message: String,
    /// JSON serialization of [`Error::info`] when present, empty otherwise.
    #[prost(string, tag = "2")]
    pub error_info_json: String,
    #[prost(bool, tag = "3")]
    pub is_validation_error: bool,
    #[prost(bool, tag = "4")]
    pub is_user_error: bool,
}

impl ProtoResponse {
    pub(crate) fn result(bytes: Vec<u8>) -> Self {
        Self { payload: Some(ProtoPayload::Result(bytes)) }
    }

    pub(crate) fn error(error: ProtoError) -> Self {
        Self { payload: Some(ProtoPayload::Error(error)) }
    }
}

pub(crate) fn is_protobuf_content_type(content_type: &str) -> bool {
    let essence = media_essence(content_type);
    essence.eq_ignore_ascii_case(CONTENT_TYPE) || essence.eq_ignore_ascii_case("application/protobuf")
}

pub(crate) fn is_json_content_type(content_type: &str) -> bool {
    media_essence(content_type).eq_ignore_ascii_case("application/json")
}

fn media_essence(content_type: &str) -> &str {
    content_type.split(';').next().unwrap_or("").trim()
}

pub(crate) fn is_protobuf_event(event: &ReceivedEvent) -> bool {
    event.headers.as_ref().is_some_and(|headers| {
        headers.iter().any(|(key, value)| key.eq_ignore_ascii_case(CONTENT_TYPE_HEADER) && is_protobuf_content_type(value))
    })
}

pub(crate) fn event_headers() -> HashMap<String, String> {
    HashMap::from([(CONTENT_TYPE_HEADER.to_string(), CONTENT_TYPE.to_string())])
}

pub(crate) fn plain_error(message: impl Into<String>) -> ProtoError {
    let message = message.into();
    tracing::error!(message, "Error at echo requests handler");
    ProtoError { message, ..Default::default() }
}

/// The Protobuf equivalent of [`crate::requests::error_response`].
pub(crate) fn error_response(error: &Error) -> ProtoError {
    let message = error.message();
    if matches!(error, Error::Auth(_) | Error::Internal(_)) {
        return plain_error(message);
    }
    ProtoError {
        message,
        error_info_json: error.info().map_or_else(String::new, |info| info.to_string()),
        is_validation_error: matches!(error, Error::Validation { .. }),
        is_user_error: matches!(error, Error::User { .. }),
    }
}
