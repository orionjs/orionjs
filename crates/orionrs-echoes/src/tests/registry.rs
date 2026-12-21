use prost::Message;
use serde::Deserialize;
use serde_json::json;

use crate::{EchoApi, EchoRequest, Echoes, RequestContract};

#[derive(Clone, Message, Deserialize)]
struct Lookup {}

impl EchoRequest for Lookup {
    const METHOD: &'static str = "lookup";
    type Response = String;
}

#[derive(Deserialize)]
struct OtherLookup {}

impl EchoRequest for OtherLookup {
    const METHOD: &'static str = "lookup";
    type Response = String;
}

#[derive(Clone, Message, Deserialize)]
struct Legacy {}

impl EchoRequest for Legacy {
    const METHOD: &'static str = "legacy";
    type Response = String;
}

struct LookupApi<const DUAL: bool>;

impl<const DUAL: bool> EchoApi for LookupApi<DUAL> {
    fn contracts() -> Vec<RequestContract> {
        vec![RequestContract::of::<Lookup>(DUAL)]
    }
}

struct LegacyApi;

impl EchoApi for LegacyApi {
    fn contracts() -> Vec<RequestContract> {
        vec![RequestContract::json::<Legacy>()]
    }
}

// A registration error must surface before the missing password error.
async fn error(echoes: Echoes) -> String {
    echoes.password("").start().await.unwrap_err().message()
}

#[tokio::test]
async fn reports_all_missing_handlers_even_on_an_empty_router() {
    let message = error(Echoes::new().strict_requests::<LookupApi<false>>().strict_requests::<LegacyApi>()).await;
    assert!(message.contains("missing handler for 'lookup'"), "{message}");
    assert!(message.contains("missing handler for 'legacy'"), "{message}");
}

#[tokio::test]
async fn rejects_duplicate_declarations_and_registrations_regardless_of_builder_order() {
    let lookup = |_: Lookup| async { Ok(String::new()) };
    let server = Echoes::new()
        .dual_request(lookup)
        .strict_requests::<LookupApi<true>>()
        .strict_requests::<LookupApi<false>>();
    let message = error(server).await;
    assert!(message.contains("duplicate declaration for 'lookup'"), "{message}");

    let server = Echoes::new().json_request(lookup).request(lookup).strict_requests::<LookupApi<true>>();
    let message = error(server).await;
    assert!(message.contains("duplicate handler for 'lookup'"), "{message}");

    // Duplicate handlers are invalid even for an extra method outside the checked API.
    let server = Echoes::new()
        .strict_requests::<LegacyApi>()
        .json_request(|_: Legacy| async { Ok(String::new()) })
        .json_request(|_: OtherLookup| async { Ok(String::new()) })
        .dual_request(lookup);
    let message = error(server).await;
    assert!(message.contains("duplicate handler for 'lookup'") && message.contains("OtherLookup"), "{message}");
}

#[tokio::test]
async fn requires_the_declared_input() {
    let server = Echoes::new()
        .strict_requests::<LookupApi<false>>()
        .json_request(|_: OtherLookup| async { Ok(String::new()) });
    let message = error(server).await;
    assert!(message.contains("wrong input for 'lookup'") && message.contains("OtherLookup"), "{message}");
}

#[tokio::test]
async fn requires_the_declared_formats() {
    let lookup = |_: Lookup| async { Ok(String::new()) };
    let server = Echoes::new()
        .strict_requests::<LookupApi<false>>()
        .strict_requests::<LegacyApi>()
        .json_request(lookup)
        .request(|_: Legacy| async { Ok(String::new()) });
    let message = error(server).await;
    assert!(message.contains("'lookup' requires Protobuf"), "{message}");
    assert!(message.contains("'legacy' requires JSON"), "{message}");
    for server in [Echoes::new().request(lookup), Echoes::new().json_request(lookup)] {
        let message = error(server.strict_requests::<LookupApi<true>>()).await;
        assert!(message.contains("'lookup' requires JSON and Protobuf"), "{message}");
    }
}

#[tokio::test]
async fn accepts_matching_handlers_and_dual_handlers_for_single_formats() {
    let lookup = |_: Lookup| async { Ok(String::new()) };
    let legacy = |_: Legacy| async { Ok(String::new()) };
    for server in [
        Echoes::new().request(lookup).json_request(legacy).strict_requests::<LookupApi<false>>(),
        Echoes::new().dual_request(lookup).dual_request(legacy).strict_requests::<LookupApi<false>>(),
        Echoes::new().dual_request(lookup).json_request(legacy).strict_requests::<LookupApi<true>>(),
    ] {
        let (_router, _handle) = server.password("secret").strict_requests::<LegacyApi>().start().await.unwrap();
    }
}

#[tokio::test]
async fn without_strict_mode_the_last_handler_still_wins() {
    let server = Echoes::new()
        .password("secret")
        .json_request(|_: OtherLookup| async { Ok("old".into()) })
        .dual_request(|_: Lookup| async { Ok("new".into()) });
    assert_eq!(server.request_names(), ["lookup"]);
    let (router, _) = server.start().await.unwrap();
    let (_, answer) = super::call(router, json!({
        "signature": crate::requests::get_signature("secret"),
        "body": {"method": "lookup", "serializedParams": "{}"}
    })).await;
    assert_eq!(answer, json!({"result": r#""new""#}));
}
