use orders_api::Order;
use orionrs_echoes::echo_api;
use prost::Message;
use serde::{Deserialize, Serialize};
use shop_types::Money;

#[derive(Clone, PartialEq, Message, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GetPayment {
    #[prost(string, tag = "1")]
    pub payment_id: String,
}

#[derive(Clone, PartialEq, Message, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PaymentDetails {
    #[prost(string, tag = "1")]
    pub payment_id: String,
    #[prost(message, required, tag = "2")]
    pub order: Order,
    #[prost(message, required, tag = "3")]
    pub paid: Money,
}

echo_api! {
    pub PaymentsClient("payments") {
        fn get_payment(GetPayment) -> PaymentDetails = "getPayment", dual;
    }
}
