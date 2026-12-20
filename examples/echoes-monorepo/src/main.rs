use orionrs::prelude::*;
use payments_api::{GetPayment, PaymentsClient};

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    let url = std::env::var("PAYMENTS_URL").unwrap_or_else(|_| "http://127.0.0.1:3102/echoes-services".into());
    let echoes = Echoes::new().service(PaymentsClient::SERVICE, url);
    let format = std::env::var("PAYMENTS_PROTOBUF").ok();
    let payments = checkout::payments_client(&echoes, format.as_deref());
    let payment_id = std::env::args().nth(1).unwrap_or_else(|| "p1".into());
    let payment = payments.get_payment(GetPayment { payment_id }).await?;
    println!("{payment:?}");
    Ok(())
}
