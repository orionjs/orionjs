use std::collections::HashMap;

use mongodb::bson::de::DeserializerOptions;
use mongodb::bson::ser::SerializerOptions;
use mongodb::bson::{self, Bson, DateTime};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::options::{DeliveryMode, OffsetReset, ReceiverMode};

/// An event as published.
#[derive(Debug, Clone)]
pub struct PublishedEvent {
    pub id: String,
    pub topic: String,
    pub data: Bson,
    /// Consumer group of the Pulse instance that published the event.
    pub publisher: Option<String>,
    pub headers: Option<HashMap<String, String>>,
    pub created_at: DateTime,
    pub expires_at: Option<DateTime>,
}

/// An event delivered to a handler.
#[derive(Debug, Clone)]
pub struct ReceivedEvent {
    pub id: String,
    pub topic: String,
    pub data: Bson,
    /// Missing only on events written before publisher identity was persisted.
    pub publisher: Option<String>,
    pub headers: Option<HashMap<String, String>>,
    pub created_at: DateTime,
    pub expires_at: Option<DateTime>,
    pub consumer_group: String,
    /// 1 on the first attempt.
    pub attempt: i64,
}

impl ReceivedEvent {
    /// The event data, deserialized as the driver reads documents (not human readable), the
    /// way [`crate::Pulse::publish`] writes it.
    #[expect(deprecated, reason = "bson's human_readable option; its replacement wraps each value")]
    pub fn data_as<T: DeserializeOwned>(&self) -> Result<T, bson::de::Error> {
        bson::from_bson_with_options(self.data.clone(), DeserializerOptions::builder().human_readable(false).build())
    }
}

/// Event data as the driver writes documents: not human readable, so a date that serializes
/// as an ISO string only for human readable formats (`orionrs_mongo::date`) is a BSON date, a
/// JS `Date` for a JS subscriber.
#[expect(deprecated, reason = "bson's human_readable option; its replacement wraps each value")]
pub(crate) fn data_to_bson<T: Serialize + ?Sized>(data: &T) -> Result<Bson, bson::ser::Error> {
    bson::to_bson_with_options(data, SerializerOptions::builder().human_readable(false).build())
}

/// The effective settings of a subscription in this process.
#[derive(Debug, Clone, PartialEq)]
pub struct SubscriptionInfo {
    pub id: String,
    pub topic: String,
    pub consumer_group: String,
    pub config_version: i64,
    pub offset_reset: OffsetReset,
    pub delivery: DeliveryMode,
    pub max_retries: i64,
    pub retry_delay_ms: f64,
    pub retry_backoff_multiplier: f64,
    pub max_concurrency: usize,
    pub receiver_mode: ReceiverMode,
    pub batch_size: i64,
}
