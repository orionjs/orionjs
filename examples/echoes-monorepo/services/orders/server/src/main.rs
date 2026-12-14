use orionrs::prelude::*;

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), orionrs::StartError> {
    App::new().echoes(orders_server::register(Echoes::new())).run().await
}
