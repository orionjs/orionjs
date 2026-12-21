use orionrs_echoes::echo_api;
use prost::Message;
use serde::{Deserialize, Serialize};
use shop_types::Money;

#[derive(Clone, PartialEq, Message, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Order {
    #[prost(string, tag = "1")]
    pub id: String,
    #[prost(message, required, tag = "2")]
    pub total: Money,
}

#[derive(Clone, PartialEq, Message, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GetOrder {
    #[prost(string, tag = "1")]
    pub order_id: String,
}

impl From<&str> for GetOrder {
    fn from(id: &str) -> Self {
        Self { order_id: id.to_owned() }
    }
}

#[derive(Clone, PartialEq, Message, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OrderCreated {
    #[prost(string, tag = "1")]
    pub order_id: String,
}

echo_api! {
    pub OrdersClient("orders") {
        #[echo(retries = 3, timeout_ms = 5000)]
        fn get_order(GetOrder) -> Order = "getOrder", dual;
        event OrderCreated = "orders.created";
    }
}
