use std::collections::HashMap;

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
    /// The event data, deserialized. An `orionrs_mongo::date` field reads a date or an ISO
    /// string.
    pub fn data_as<T: DeserializeOwned>(&self) -> Result<T, bson::de::Error> {
        bson::from_bson(self.data.clone())
    }
}

/// Event data as `bson::to_bson` writes it (a `uuid::Uuid` is a string, as JS writes it), but
/// with an `orionrs_mongo::date` as a BSON date, a JS `Date` for a JS subscriber.
pub(crate) fn data_to_bson<T: Serialize + ?Sized>(data: &T) -> Result<Bson, bson::ser::Error> {
    orionrs_mongo::date::to_bson_with_dates(data)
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
