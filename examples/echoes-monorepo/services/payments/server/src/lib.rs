use orders_api::OrdersClient;
use orionrs::prelude::*;
use payments_api::{GetPayment, PaymentDetails};
use shop_types::Money;

pub fn orders_client(echoes: &Echoes, protobuf: Option<&str>) -> OrdersClient {
    let client = OrdersClient::new(echoes.requester());
    if protobuf == Some("0") { client } else { client.with_protobuf() }
}

pub fn register(echoes: Echoes, orders: OrdersClient) -> Echoes {
    echoes.dual_request(move |query: GetPayment| {
        let orders = orders.clone();
        async move {
            // The example has a single payment of USD 5.00 against order o1.
            if query.payment_id != "p1" {
                return Err(Error::user("paymentNotFound", "Payment not found"));
            }
            let order = orders.get_order("o1").await?;
            let paid = Money { amount_minor: 500, currency: order.total.currency.clone() };
            Ok(PaymentDetails { payment_id: query.payment_id, order, paid })
        }
    })
}
