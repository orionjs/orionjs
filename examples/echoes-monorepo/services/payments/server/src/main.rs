use orders_api::OrdersClient;
use orionrs::prelude::*;

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), orionrs::StartError> {
    let url = std::env::var("ORDERS_URL").unwrap_or_else(|_| "http://127.0.0.1:3101/echoes-services".into());
    let echoes = Echoes::new().service(OrdersClient::SERVICE, url);
    let mut orders = OrdersClient::new(echoes.requester());
    if std::env::var("ORDERS_PROTOBUF").as_deref() == Ok("1") {
        orders = orders.with_protobuf();
    }
    App::new().echoes(payments_server::register(echoes, orders)).run().await
}
