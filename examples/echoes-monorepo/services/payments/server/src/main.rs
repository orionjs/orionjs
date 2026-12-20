use orders_api::OrdersClient;
use orionrs::prelude::*;

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), orionrs::StartError> {
    let url = std::env::var("ORDERS_URL").unwrap_or_else(|_| "http://127.0.0.1:3101/echoes-services".into());
    let echoes = Echoes::new().service(OrdersClient::SERVICE, url);
    let format = std::env::var("ORDERS_PROTOBUF").ok();
    let orders = payments_server::orders_client(&echoes, format.as_deref());
    App::new().echoes(payments_server::register(echoes, orders)).run().await
}
