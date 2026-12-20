use orionrs::prelude::Echoes;
use payments_api::PaymentsClient;

pub fn payments_client(echoes: &Echoes, protobuf: Option<&str>) -> PaymentsClient {
    let client = PaymentsClient::new(echoes.requester());
    if protobuf == Some("0") { client } else { client.with_protobuf() }
}
