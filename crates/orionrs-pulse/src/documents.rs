//! The MongoDB documents, shared with JS Pulse. Numbers are read leniently (the JS driver
//! stores integers as Int32 or Double) and written the way the JS driver writes them.

use std::collections::HashMap;

use mongodb::bson::{Bson, DateTime, Document, Timestamp, doc};
use serde::{Deserialize, Deserializer};

use crate::options::{DeliveryMode, OffsetReset, ReceiverMode, ResolvedSubscribeOptions};

pub(crate) fn now_ms() -> i64 {
    DateTime::now().timestamp_millis()
}

pub(crate) fn new_id() -> String {
    uuid::Uuid::now_v7().to_string()
}

/// An integer as a JS number (a double), the way the JS package computes with it.
#[expect(clippy::cast_precision_loss, reason = "JS numbers are doubles; this mirrors the JS math")]
pub(crate) fn int_to_js(value: i64) -> f64 {
    value as f64
}

/// A JS number as an integer: truncated toward zero, saturating out of range values (NaN is 0).
#[expect(clippy::cast_possible_truncation, reason = "truncating and saturating is the intent")]
pub(crate) fn js_to_int(value: f64) -> i64 {
    value as i64
}

/// A number as the JS driver serializes it: Int32 when it is an integer that fits, else Double.
pub(crate) fn js_number(value: f64) -> Bson {
    if value.fract() == 0.0 && value >= f64::from(i32::MIN) && value <= f64::from(i32::MAX) {
        #[expect(clippy::cast_possible_truncation, reason = "an integer checked to fit in i32")]
        Bson::Int32(value as i32)
    } else {
        Bson::Double(value)
    }
}

pub(crate) fn js_int(value: i64) -> Bson {
    match i32::try_from(value) {
        Ok(value) => Bson::Int32(value),
        Err(_) => Bson::Double(int_to_js(value)),
    }
}

pub(crate) fn bson_f64(value: &Bson) -> Option<f64> {
    match value {
        Bson::Int32(value) => Some(f64::from(*value)),
        Bson::Int64(value) => Some(int_to_js(*value)),
        Bson::Double(value) => Some(*value),
        _ => None,
    }
}

fn lenient_f64<'de, D: Deserializer<'de>>(deserializer: D) -> Result<f64, D::Error> {
    let value = Bson::deserialize(deserializer)?;
    bson_f64(&value).ok_or_else(|| serde::de::Error::custom(format!("expected a number, found {value}")))
}

fn lenient_i64<'de, D: Deserializer<'de>>(deserializer: D) -> Result<i64, D::Error> {
    lenient_f64(deserializer).map(js_to_int)
}

fn lenient_option_i64<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<i64>, D::Error> {
    let value = Option::<Bson>::deserialize(deserializer)?;
    Ok(value.as_ref().and_then(bson_f64).map(js_to_int))
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct EventDocument {
    #[serde(rename = "_id")]
    pub id: String,
    pub topic: String,
    #[serde(default)]
    pub data: Bson,
    pub publisher: Option<String>,
    pub headers: Option<Document>,
    pub created_at: DateTime,
    pub sequence: Timestamp,
    pub expires_at: Option<DateTime>,
}

impl EventDocument {
    pub fn headers_map(&self) -> Option<HashMap<String, String>> {
        self.headers.as_ref().map(|headers| {
            headers
                .iter()
                .filter_map(|(key, value)| value.as_str().map(|value| (key.clone(), value.to_string())))
                .collect()
        })
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SubscriptionDocument {
    #[serde(rename = "_id")]
    pub id: String,
    pub consumer_group: String,
    pub topic: String,
    #[serde(default, deserialize_with = "lenient_option_i64")]
    pub config_version: Option<i64>,
    pub offset_reset: String,
    pub delivery: String,
    #[serde(deserialize_with = "lenient_i64")]
    pub max_retries: i64,
    #[serde(deserialize_with = "lenient_f64")]
    pub retry_delay_ms: f64,
    #[serde(deserialize_with = "lenient_f64")]
    pub retry_backoff_multiplier: f64,
    pub receiver_mode: Option<String>,
    #[serde(default, deserialize_with = "lenient_option_i64")]
    pub batch_size: Option<i64>,
    pub cursor_sequence: Option<Timestamp>,
    pub cursor_sequence_event_id: Option<String>,
    pub discovery_lock_owner: Option<String>,
    pub discovery_lock_token: Option<String>,
    pub discovery_locked_until: Option<DateTime>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DeliveryDocument {
    #[serde(rename = "_id")]
    pub id: String,
    pub event_id: String,
    pub event_ids: Option<Vec<String>>,
    pub consumer_group: String,
    pub topic: String,
    #[serde(default, deserialize_with = "lenient_option_i64")]
    pub attempt: Option<i64>,
    pub attempt_id: Option<String>,
    pub attempt_created_at: Option<DateTime>,
    pub next_attempt_at: Option<DateTime>,
    pub started_at: Option<DateTime>,
    pub lock_owner: Option<String>,
    pub lock_token: Option<String>,
    pub locked_at: Option<DateTime>,
    pub locked_until: Option<DateTime>,
    pub heartbeat_at: Option<DateTime>,
}

impl DeliveryDocument {
    /// The events of the delivery, in order. Single-event deliveries predate `eventIds`.
    pub fn delivery_event_ids(&self) -> Vec<String> {
        match &self.event_ids {
            Some(ids) if !ids.is_empty() => ids.clone(),
            _ => vec![self.event_id.clone()],
        }
    }

    /// The claimed attempt, if every field of it is present.
    pub fn attempt_context(&self) -> Option<AttemptContext> {
        Some(AttemptContext {
            id: self.attempt_id.clone()?,
            attempt: self.attempt?,
            created_at: self.attempt_created_at?,
            next_attempt_at: self.next_attempt_at?,
            started_at: self.started_at?,
            locked_at: self.locked_at?,
            locked_until: self.locked_until?,
            heartbeat_at: self.heartbeat_at?,
            lock_owner: self.lock_owner.clone()?,
            lock_token: self.lock_token.clone()?,
        })
    }
}

#[derive(Debug, Clone)]
pub(crate) struct AttemptContext {
    pub id: String,
    pub attempt: i64,
    pub created_at: DateTime,
    pub next_attempt_at: DateTime,
    pub started_at: DateTime,
    pub locked_at: DateTime,
    pub locked_until: DateTime,
    pub heartbeat_at: DateTime,
    pub lock_owner: String,
    pub lock_token: String,
}

/// `{code, name, message, stack?}`, as stored on deliveries.
#[derive(Debug, Clone)]
pub(crate) struct ExecutionError {
    pub code: String,
    pub name: String,
    pub message: String,
    pub stack: Option<String>,
}

impl ExecutionError {
    pub fn to_document(&self) -> Document {
        let mut document = doc! {"code": &self.code, "name": &self.name, "message": &self.message};
        if let Some(stack) = &self.stack {
            document.insert("stack", stack);
        }
        document
    }
}

/// The persisted settings of a subscription document (`subscriptionConfig` in JS).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PersistedConfig {
    pub config_version: i64,
    pub offset_reset: String,
    pub delivery: String,
    pub max_retries: f64,
    pub retry_delay_ms: f64,
    pub retry_backoff_multiplier: f64,
    pub receiver_mode: String,
    pub batch_size: f64,
}

impl PersistedConfig {
    pub fn from_document(document: &SubscriptionDocument) -> Self {
        Self {
            config_version: document.config_version.unwrap_or(0),
            offset_reset: document.offset_reset.clone(),
            delivery: document.delivery.clone(),
            max_retries: int_to_js(document.max_retries),
            retry_delay_ms: document.retry_delay_ms,
            retry_backoff_multiplier: document.retry_backoff_multiplier,
            receiver_mode: document.receiver_mode.clone().unwrap_or_else(|| "single".to_string()),
            batch_size: int_to_js(document.batch_size.unwrap_or(1)),
        }
    }

    pub fn from_options(options: &ResolvedSubscribeOptions) -> Self {
        Self {
            config_version: options.config_version,
            offset_reset: options.offset_reset.as_str().to_string(),
            delivery: options.delivery.as_str().to_string(),
            max_retries: int_to_js(options.max_retries),
            retry_delay_ms: options.retry_delay_ms,
            retry_backoff_multiplier: options.retry_backoff_multiplier,
            receiver_mode: options.receiver_mode.as_str().to_string(),
            batch_size: int_to_js(options.batch_size),
        }
    }

    pub fn to_document(&self) -> Document {
        doc! {
            "configVersion": js_int(self.config_version),
            "offsetReset": &self.offset_reset,
            "delivery": &self.delivery,
            "maxRetries": js_number(self.max_retries),
            "retryDelayMs": js_number(self.retry_delay_ms),
            "retryBackoffMultiplier": js_number(self.retry_backoff_multiplier),
            "receiverMode": &self.receiver_mode,
            "batchSize": js_number(self.batch_size),
        }
    }

    /// `JSON.stringify` of the JS object, for error messages.
    pub fn to_json(&self) -> String {
        let number = |value: f64| crate::documents::format_number(value);
        format!(
            "{{\"configVersion\":{},\"offsetReset\":\"{}\",\"delivery\":\"{}\",\"maxRetries\":{},\"retryDelayMs\":{},\"retryBackoffMultiplier\":{},\"receiverMode\":\"{}\",\"batchSize\":{}}}",
            self.config_version,
            self.offset_reset,
            self.delivery,
            number(self.max_retries),
            number(self.retry_delay_ms),
            number(self.retry_backoff_multiplier),
            self.receiver_mode,
            number(self.batch_size),
        )
    }
}

pub(crate) fn format_number(value: f64) -> String {
    if value.fract() == 0.0 && value.abs() < 1e21 { format!("{}", js_to_int(value)) } else { value.to_string() }
}

/// The local options of a subscription from its document (`optionsFromDocument` in JS).
/// Values JS wouldn't have written fall back to the defaults.
pub(crate) fn options_from_document(
    document: &SubscriptionDocument,
    configured_max_concurrency: usize,
) -> ResolvedSubscribeOptions {
    ResolvedSubscribeOptions {
        config_version: document.config_version.unwrap_or(0),
        offset_reset: OffsetReset::parse(&document.offset_reset).unwrap_or(OffsetReset::Latest),
        delivery: DeliveryMode::parse(&document.delivery).unwrap_or(DeliveryMode::AtLeastOnce),
        max_retries: document.max_retries,
        retry_delay_ms: document.retry_delay_ms,
        retry_backoff_multiplier: document.retry_backoff_multiplier,
        max_concurrency: configured_max_concurrency,
        receiver_mode: document
            .receiver_mode
            .as_deref()
            .and_then(ReceiverMode::parse)
            .unwrap_or(ReceiverMode::Single),
        batch_size: document.batch_size.unwrap_or(1),
    }
}

/// Legacy and omitted versions are version 0.
pub(crate) fn config_version_filter(config_version: i64) -> Document {
    if config_version != 0 {
        return doc! {"configVersion": js_int(config_version)};
    }
    doc! {"$or": [{"configVersion": 0}, {"configVersion": {"$exists": false}}]}
}

pub(crate) fn date(ms: i64) -> DateTime {
    DateTime::from_millis(ms)
}

/// A local subscription's document and the options derived from it.
pub(crate) struct ResolvedLocal {
    pub document: SubscriptionDocument,
    pub options: ResolvedSubscribeOptions,
}
