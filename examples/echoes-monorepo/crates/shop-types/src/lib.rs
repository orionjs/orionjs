use prost::Message;
use serde::{Deserialize, Serialize};

/// An amount in the currency's smallest unit. USD 12.90 is 1290.
#[derive(Clone, PartialEq, Message, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Money {
    #[prost(int64, tag = "1")]
    pub amount_minor: i64,
    #[prost(string, tag = "2")]
    pub currency: String,
}
