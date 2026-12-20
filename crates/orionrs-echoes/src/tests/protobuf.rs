//! Binary Protobuf request, response, error, gradual-migration, and Pulse event tests.

use std::sync::{Arc, Mutex};

use axum::body::{Body, to_bytes};
use axum::http::{StatusCode, header::CONTENT_TYPE};
use axum::response::Response;
use axum::routing::post;
use orionrs_core::Error;
use orionrs_pulse::ReceivedEvent;
use orionrs_pulse::bson::{Binary, DateTime, Document, doc, spec::BinarySubtype};
use prost::Message;
use serde::{Deserialize, Serialize};
use serde_json::json;
use tower::ServiceExt;

use super::events::{drop_database, earliest, pulse, test_database, wait_for};
use crate::echo::EventHandler;
use crate::protobuf::{self, ProtoPayload, ProtoRequest, ProtoResponse};
use crate::{BatchItem, EchoEvent, EchoRequest, Echoes, EventContext, EventOptions, Requester};

/// Dual-format request (supports both Serde JSON and binary Protobuf for gradual adoption).
#[derive(Clone, PartialEq, Message, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GetOrder {
    #[prost(string, tag = "1")]
    order_id: String,
    #[prost(bool, tag = "2")]
    include_items: bool,
}

#[derive(Clone, PartialEq, Message, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct OrderReply {
    #[prost(string, tag = "1")]
    order_id: String,
    #[prost(int64, tag = "2")]
    total_cents: i64,
    #[prost(string, repeated, tag = "3")]
    items: Vec<String>,
}

/// Protobuf-only request (no `serde` derives at all), also tests 0-byte empty proto3 payloads.
#[derive(Clone, PartialEq, Message)]
struct ProtoOnlyPing {
    #[prost(string, tag = "1")]
    note: String,
    #[prost(bytes = "vec", tag = "2")]
    raw: Vec<u8>,
}

#[derive(Clone, PartialEq, Message)]
struct ProtoOnlyPong {
    #[prost(string, tag = "1")]
    reply: String,
    #[prost(uint32, tag = "2")]
    raw_len: u32,
}

/// JSON-only request to verify rejection when called over Protobuf.
#[derive(Clone, PartialEq, Message, Serialize, Deserialize)]
struct LegacyOnly {
    #[prost(string, tag = "1")]
    id: String,
}

#[derive(Serialize, Deserialize)]
struct LegacyList {
    ids: Vec<String>,
}

crate::echo_api! {
    OrdersClient("orders") {
        fn ping(ProtoOnlyPing) -> ProtoOnlyPong = "protoOnlyPing";
        fn get_order(GetOrder) -> OrderReply = "getOrder", dual;
        fn legacy_only(LegacyOnly) -> String = "legacyOnly", json;
        fn list(LegacyList) -> Vec<String> = "list", json;
    }
}

/// Dual-format request to verify every error variant over Protobuf.
#[derive(Clone, PartialEq, Message, Serialize, Deserialize)]
struct TriggerError {
    #[prost(string, tag = "1")]
    kind: String,
}

#[derive(Clone, PartialEq, Message, Serialize, Deserialize)]
struct EmptyReply {}

impl EchoRequest for TriggerError {
    const METHOD: &'static str = "triggerError";
    type Response = EmptyReply;
    const SERVICE: Option<&'static str> = Some("orders");
}

fn receiver() -> Echoes {
    Echoes::new()
        .password("test-secret")
        .dual_request(|params: GetOrder| async move {
            let items = if params.include_items { vec!["burger".into(), "fries".into()] } else { vec![] };
            Ok(OrderReply { order_id: params.order_id, total_cents: 1290, items })
        })
        .protobuf_request(|params: ProtoOnlyPing| async move {
            let raw_len = u32::try_from(params.raw.len()).unwrap_or(u32::MAX);
            Ok(ProtoOnlyPong { reply: params.note, raw_len })
        })
        .json_request(|params: LegacyOnly| async move { Ok(params.id) })
        .dual_request(|params: TriggerError| async move {
            match params.kind.as_str() {
                "user" => Err(Error::user_with_extra("notFound", "Order missing", json!({"id": 7}))),
                "validation" => Err(Error::validation_with_labels(
                    [("orderId", "required"), ("amount", "numberTooSmall")],
                    [("orderId", "Order"), ("amount", "Amount")],
                )),
                "permissions" => Err(Error::permissions("orders.write")),
                "auth" => Err(Error::auth("expired")),
                "internal" => Err(Error::internal("database offline")),
                _ => Ok(EmptyReply {}),
            }
        })
}

async fn client() -> Requester {
    client_for(receiver()).await
}

async fn client_for(receiver: Echoes) -> Requester {
    let (echoes, _) = receiver.start().await.unwrap();
    let router = echoes
        .route(
            "/redirect",
            post(|| async {
                Response::builder()
                    .status(307)
                    .header("location", "/echoes-services")
                    .body(Body::empty())
                    .unwrap()
            }),
        )
        .route(
            "/legacy-json-error",
            post(|| async {
                axum::Json(json!({
                    "error": "Echoes invalid signature",
                    "errorInfo": null,
                    "isValidationError": false,
                    "isUserError": false,
                }))
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    Echoes::new()
        .password("test-secret")
        .service("orders", format!("http://{addr}/echoes-services"))
        .service("redirect", format!("http://{addr}/redirect"))
        .service("legacy", format!("http://{addr}/legacy-json-error"))
        .requester()
}

#[tokio::test]
async fn dual_request_serves_both_json_and_protobuf_callers() {
    let requester = client().await;

    let params = GetOrder { order_id: "ord-1".into(), include_items: true };
    let expected = OrderReply {
        order_id: "ord-1".into(),
        total_cents: 1290,
        items: vec!["burger".into(), "fries".into()],
    };

    assert_eq!(requester.send(&params).await.unwrap(), expected);
    assert_eq!(requester.send_json(&params).await.unwrap(), expected);
    assert_eq!(requester.send_protobuf(&params).await.unwrap(), expected);
}

#[tokio::test]
async fn generated_client_switches_only_dual_methods() {
    fn server() -> Echoes {
        Echoes::new()
            .password("test-secret")
            .request(|p: ProtoOnlyPing| async move { Ok(ProtoOnlyPong { reply: p.note, raw_len: 0 }) })
            .json_request(|p: LegacyOnly| async move { Ok(p.id) })
            .json_request(|p: LegacyList| async move { Ok(p.ids) })
    }

    async fn check(orders: &OrdersClient) {
        let pong = orders.ping(ProtoOnlyPing { note: "ping".into(), raw: vec![] }).await.unwrap();
        assert_eq!(pong.reply, "ping");
        let reply = orders.get_order(GetOrder { order_id: "1".into(), include_items: false }).await.unwrap();
        assert_eq!(reply.order_id, "1");
        assert_eq!(orders.legacy_only(LegacyOnly { id: "2".into() }).await.unwrap(), "2");
        assert_eq!(orders.list(LegacyList { ids: vec!["3".into()] }).await.unwrap(), ["3"]);
    }

    // Each server accepts just one format for getOrder, so a wrong choice fails the call.
    let get_order = |p: GetOrder| async move { Ok(OrderReply { order_id: p.order_id, ..OrderReply::default() }) };
    let binary = OrdersClient::new(client_for(server().request(get_order)).await);
    let json = OrdersClient::new(client_for(server().json_request(get_order)).await);
    check(&binary).await;
    // A dual method must not retry a failed Protobuf call as JSON.
    let error = json.get_order(GetOrder::default()).await.unwrap_err();
    assert!(error.message().contains("does not support protobuf"));
    check(&json.with_json()).await;
    check(&binary.with_json().with_protobuf()).await;
}

#[tokio::test]
async fn protobuf_only_request_handles_binary_and_empty_messages_and_rejects_json() {
    let requester = client().await;

    // Binary payload with arbitrary non-UTF-8 bytes.
    let input = ProtoOnlyPing { note: "hi".into(), raw: vec![0, 1, 255, 128] };
    let reply = requester.send(&input).await.unwrap();
    assert_eq!(reply, ProtoOnlyPong { reply: "hi".into(), raw_len: 4 });
    assert_eq!(requester.request("orders", &input).await.unwrap(), reply);
    assert_eq!(requester.call::<ProtoOnlyPong>("orders", "protoOnlyPing", &input).await.unwrap(), reply);

    // Empty proto3 message (0 encoded bytes on both request and response).
    let empty_input = ProtoOnlyPing::default();
    assert!(empty_input.encode_to_vec().is_empty());
    let empty_reply = requester.send_protobuf(&empty_input).await.unwrap();
    assert_eq!(empty_reply, ProtoOnlyPong::default());
    assert!(empty_reply.encode_to_vec().is_empty());

    // Legacy JSON caller hitting a Protobuf-only method gets a clear error.
    let err = requester.call_json::<serde_json::Value>("orders", "protoOnlyPing", json!({})).await.unwrap_err();
    assert_eq!(
        err,
        Error::Internal(
            "Echoes request error calling orders/protoOnlyPing: Echo named protoOnlyPing only accepts protobuf requests"
                .into()
        )
    );
}

#[tokio::test]
async fn protobuf_caller_on_json_only_method_gets_clear_error() {
    let requester = client().await;

    let err = requester.request("orders", &LegacyOnly::default()).await.unwrap_err();
    assert_eq!(
        err,
        Error::Internal(
            "Echoes request error calling orders/legacyOnly: Echo named legacyOnly does not support protobuf".into()
        )
    );
}

#[tokio::test]
async fn protobuf_preserves_user_validation_permissions_internal_and_auth_errors() {
    let requester = client().await;

    // UserError with extra JSON.
    let err = requester.send_protobuf(&TriggerError { kind: "user".into() }).await.unwrap_err();
    assert_eq!(err, Error::user_with_extra("notFound", "Order missing", json!({"id": 7})));

    // ValidationError with ordered keys and labels.
    let err = requester.send_protobuf(&TriggerError { kind: "validation".into() }).await.unwrap_err();
    assert_eq!(
        err,
        Error::validation_with_labels(
            [("orderId", "required"), ("amount", "numberTooSmall")],
            [("orderId", "Order"), ("amount", "Amount")],
        )
    );

    // PermissionsError and InternalError become Internal with the echoes prefix (same as JSON).
    let err = requester.send_protobuf(&TriggerError { kind: "permissions".into() }).await.unwrap_err();
    assert_eq!(
        err,
        Error::Internal(
            "Echoes request error calling orders/triggerError: Client is not allowed to perform this action [orders.write]"
                .into()
        )
    );

    let err = requester.send_protobuf(&TriggerError { kind: "internal".into() }).await.unwrap_err();
    assert_eq!(err, Error::Internal("Echoes request error calling orders/triggerError: database offline".into()));

    let err = requester.send_protobuf(&TriggerError { kind: "auth".into() }).await.unwrap_err();
    assert_eq!(err, Error::Internal("Echoes request error calling orders/triggerError: expired".into()));
}

#[tokio::test]
async fn handles_redirects_and_legacy_json_errors() {
    let requester = client().await;

    // Redirect 307 preserves binary body and Content-Type.
    let reply = requester
        .request_protobuf("redirect", &GetOrder { order_id: "redir".into(), include_items: false })
        .await
        .unwrap();
    assert_eq!(reply.order_id, "redir");

    // Legacy JSON server returning a JSON error to a Protobuf caller surfaces the remote error clearly.
    let err = requester
        .request_protobuf("legacy", &GetOrder { order_id: "1".into(), include_items: false })
        .await
        .unwrap_err();
    assert_eq!(err, Error::Internal("Echoes request error calling legacy/getOrder: Echoes invalid signature".into()));
}

#[tokio::test]
async fn accepts_alternate_media_type_and_rejects_invalid_requests() {
    let (router, _) = receiver().start().await.unwrap();
    let req = ProtoRequest {
        method: "getOrder".into(),
        service: "orders".into(),
        params: GetOrder { order_id: "alt".into(), include_items: false }.encode_to_vec(),
        date_ms: 0,
        signature: crate::requests::get_signature("test-secret"),
    };
    let post = |bytes: Vec<u8>| {
        let request = axum::extract::Request::post("/echoes-services")
            .header(CONTENT_TYPE, "application/protobuf; charset=binary")
            .body(Body::from(bytes))
            .unwrap();
        router.clone().oneshot(request)
    };
    let response = post(req.encode_to_vec()).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()[CONTENT_TYPE], protobuf::CONTENT_TYPE);
    let decoded = ProtoResponse::decode(to_bytes(response.into_body(), usize::MAX).await.unwrap()).unwrap();
    let Some(ProtoPayload::Result(bytes)) = decoded.payload else { panic!("expected result") };
    assert_eq!(OrderReply::decode(bytes.as_slice()).unwrap().order_id, "alt");

    let wrong_signature = ProtoRequest { signature: "invalid".into(), ..req };
    let response = post(wrong_signature.encode_to_vec()).await.unwrap();
    let decoded = ProtoResponse::decode(to_bytes(response.into_body(), usize::MAX).await.unwrap()).unwrap();
    assert!(matches!(decoded.payload, Some(ProtoPayload::Error(e)) if e.message == "Echoes invalid signature"));

    assert_eq!(post(vec![0xff; 11]).await.unwrap().status(), StatusCode::BAD_REQUEST);
    assert_eq!(post(vec![0; 10 * 1024 * 1024 + 1]).await.unwrap().status(), StatusCode::PAYLOAD_TOO_LARGE);
}

// --- Pulse event tests (MongoDB) ---

#[derive(Clone, PartialEq, Message, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DualOrderEvent {
    #[prost(int32, tag = "1")]
    id: i32,
    #[prost(string, tag = "2")]
    label: String,
}

impl EchoEvent for DualOrderEvent {
    const TOPIC: &'static str = "order.dual";
}

#[derive(Clone, PartialEq, Message)]
struct ProtoOnlyEvent {
    #[prost(string, tag = "1")]
    code: String,
}

impl EchoEvent for ProtoOnlyEvent {
    const TOPIC: &'static str = "order.proto.only";
}

#[tokio::test]
async fn publishes_and_consumes_both_formats_over_pulse() {
    let database = test_database("protobuf").await;
    let received = Arc::new(Mutex::new(Vec::new()));
    let batches = Arc::new(Mutex::new(Vec::new()));
    let (events, codes) = (received.clone(), batches.clone());
    let echoes = Echoes::new()
        .pulse(pulse(&database))
        .subscription_defaults(earliest())
        .dual_event(move |event: DualOrderEvent, _: EventContext| {
            events.lock().unwrap().push(event);
            async { Ok(()) }
        })
        .batch_event(50, EventOptions::default(), move |items: Vec<BatchItem<ProtoOnlyEvent>>| {
            codes.lock().unwrap().extend(items.into_iter().map(|item| item.params.code));
            async { Ok(()) }
        });
    let publisher = echoes.publisher();
    let (_, handle) = echoes.start().await.unwrap();
    let legacy = DualOrderEvent { id: 1, label: "legacy".into() };
    let binary = DualOrderEvent { id: 2, label: "binary".into() };
    publisher.publish_bson(&legacy).await.unwrap();
    let sent = publisher.publish(&binary).await.unwrap();
    publisher.publish_protobuf(&ProtoOnlyEvent::default()).await.unwrap();

    assert!(wait_for(|| received.lock().unwrap().len() == 2 && !batches.lock().unwrap().is_empty()).await);
    handle.stop().await;
    let mut received = received.lock().unwrap().clone();
    received.sort_by_key(|event| event.id);
    assert_eq!(received, [legacy, binary.clone()]);
    assert_eq!(*batches.lock().unwrap(), [""]);

    let stored = database.collection::<Document>("orionjs.pulse.events")
        .find_one(doc! { "_id": &sent.id }).await.unwrap().unwrap();
    assert_eq!(stored.get_document("data").unwrap().get_binary_generic("params").unwrap(), &binary.encode_to_vec());
    assert_eq!(stored.get_document("headers").unwrap().get_str("content-type").unwrap(), protobuf::CONTENT_TYPE);
    drop_database(database).await;
}

fn event(params: impl Into<orionrs_pulse::bson::Bson>) -> ReceivedEvent {
    ReceivedEvent {
        id: "1".into(),
        topic: DualOrderEvent::TOPIC.into(),
        data: doc! { "params": params.into() }.into(),
        publisher: None,
        headers: None,
        created_at: DateTime::now(),
        expires_at: None,
        consumer_group: "billing".into(),
        attempt: 1,
    }
}

#[tokio::test]
async fn decodes_a_mixed_batch_in_one_call() {
    let echoes = Echoes::new().dual_batch_event(2, EventOptions::default(), |items: Vec<BatchItem<DualOrderEvent>>| async move {
        assert_eq!(items.iter().map(|item| item.params.id).collect::<Vec<_>>(), [1, 2]);
        Ok(())
    });
    let EventHandler::Batch { handler, .. } = &echoes.events[DualOrderEvent::TOPIC].handler else { panic!() };
    let legacy = event(doc! {"id": 1, "label": "legacy"});
    let bytes = DualOrderEvent { id: 2, label: "binary".into() }.encode_to_vec();
    let mut binary = event(Binary { subtype: BinarySubtype::Generic, bytes });
    binary.headers = Some(protobuf::event_headers());
    handler(vec![legacy, binary]).await.unwrap();
}

#[tokio::test]
async fn single_format_handlers_require_matching_event_metadata() {
    let proto = Echoes::new().event(|_: DualOrderEvent, _| async { Ok(()) });
    let legacy = Echoes::new().bson_event(|_: DualOrderEvent, _| async { Ok(()) });
    let EventHandler::Single(proto) = &proto.events[DualOrderEvent::TOPIC].handler else { panic!() };
    let EventHandler::Single(legacy) = &legacy.events[DualOrderEvent::TOPIC].handler else { panic!() };

    // Empty bytes are a valid default message, even when published as legacy binary data.
    let mut binary = event(Binary { subtype: BinarySubtype::Generic, bytes: vec![] });
    assert!(proto(binary.clone()).await.is_err());
    binary.headers = Some(protobuf::event_headers());
    assert!(legacy(binary.clone()).await.unwrap_err().message.contains("encoded as protobuf"));
    proto(binary).await.unwrap();

    let mut wrong_subtype = event(Binary { subtype: BinarySubtype::UserDefined(128), bytes: vec![] });
    wrong_subtype.headers = Some(protobuf::event_headers());
    assert!(proto(wrong_subtype).await.is_err());
}
