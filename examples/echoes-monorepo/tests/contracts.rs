use orders_api::{GetOrder, Order, OrderCreated, OrdersClient};
use orionrs::axum::{extract::Request, middleware::{self, Next}};
use orionrs::echoes::prost::Message;
use orionrs::prelude::*;
use payments_api::{GetPayment, PaymentDetails, PaymentsClient};
use serde_json::json;
use shop_types::Money;

fn peer() -> Echoes {
    Echoes::new().password("contract-test")
}

// Bind before spawning so the caller can connect as soon as this returns.
async fn serve(echoes: Echoes, expected_type: &'static str) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let check = middleware::from_fn(move |request: Request, next: Next| async move {
        assert_eq!(request.headers()["content-type"], expected_type);
        next.run(request).await
    });
    let app = App::new().echoes(echoes.layer(check));
    tokio::spawn(app.serve(listener, std::future::pending()));
    format!("http://{address}/echoes-services")
}

#[tokio::test]
async fn both_calls_default_to_protobuf_and_can_switch_to_json_independently() {
    let default = (None, "application/x-protobuf");
    let json = (Some("0"), "application/json");
    let protobuf = (Some("1"), "application/x-protobuf");
    for ((orders_flag, orders_type), (payments_flag, payments_type)) in [
        (default, default), (json, default), (default, json), (json, json), (protobuf, protobuf),
    ] {
        let url = serve(orders_server::register(peer()), orders_type).await;
        let echoes = peer().service(OrdersClient::SERVICE, url);
        let orders = payments_server::orders_client(&echoes, orders_flag);
        let error = orders.get_order("missing").await.unwrap_err();
        assert_eq!(error, Error::user("orderNotFound", "Order not found"));

        let url = serve(payments_server::register(echoes, orders), payments_type).await;
        let payments = checkout::payments_client(&peer().service(PaymentsClient::SERVICE, url), payments_flag);
        let payment: PaymentDetails = payments.get_payment(GetPayment { payment_id: "p1".into() }).await.unwrap();
        let _: &Order = &payment.order;
        let _: &Money = &payment.paid;
        assert_eq!(serde_json::to_value(payment).unwrap(), json!({
            "paymentId": "p1",
            "order": {"id": "o1", "total": {"amountMinor": 1290, "currency": "USD"}},
            "paid": {"amountMinor": 500, "currency": "USD"}
        }));
    }
}

#[test]
fn public_names_and_event_fields_are_stable() {
    assert_eq!(GetOrder::SERVICE, Some("orders"));
    assert_eq!(GetOrder::METHOD, "getOrder");
    assert_eq!(OrderCreated::TOPIC, "orders.created");
    let event = OrderCreated { order_id: "o1".into() };
    // A stored Protobuf event with order_id in field 1 must remain readable.
    assert_eq!(OrderCreated::decode(&b"\x0a\x02o1"[..]).unwrap(), event);
    assert_eq!(serde_json::to_value(event).unwrap(), json!({"orderId": "o1"}));
}
