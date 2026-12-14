use orders_api::{GetOrder, Order, OrderCreated, OrdersClient};
use orionrs::axum::{extract::Request, middleware::{self, Next}};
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
async fn payment_and_order_can_switch_formats_independently() {
    const JSON: &str = "application/json";
    const PROTO: &str = "application/x-protobuf";
    for (orders_type, payments_type) in [(JSON, PROTO), (PROTO, JSON)] {
        let url = serve(orders_server::register(peer()), orders_type).await;
        let echoes = peer().service(OrdersClient::SERVICE, url);
        let mut orders = OrdersClient::new(echoes.requester());
        if orders_type == PROTO {
            orders = orders.with_protobuf();
        }
        let error = orders.get_order("missing").await.unwrap_err();
        assert_eq!(error, Error::user("orderNotFound", "Order not found"));

        let url = serve(payments_server::register(echoes, orders), payments_type).await;
        let mut payments = PaymentsClient::new(peer().service(PaymentsClient::SERVICE, url).requester());
        if payments_type == PROTO {
            payments = payments.with_protobuf();
        }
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
    assert_eq!(serde_json::to_value(event).unwrap(), json!({"orderId": "o1"}));
}
