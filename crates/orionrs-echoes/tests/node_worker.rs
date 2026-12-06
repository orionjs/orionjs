//! The host with a real Orionjs worker (tests/js/worker.ts, run with bun): the app's event
//! echoes are consumed by Rust and run in Node, and its request echoes are forwarded.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::body::{Body, to_bytes};
use axum::extract::Request;
use orionrs_core::node::{Node, NodeProcess};
use orionrs_echoes::orionrs_pulse::bson::{DateTime, Document, doc};
use orionrs_echoes::orionrs_pulse::mongodb::Client;
use orionrs_echoes::orionrs_pulse::{ConnectOptions, OffsetReset, SubscribeOptions};
use orionrs_echoes::{EchoEvent, EchoRequest, Echoes, EventContext};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tower::ServiceExt;

const SIGNATURE: &str = "4b28dcf94896a8825bf4b7c14d2e056a2ab14d20";

/// Handled by the app, which answers with `js.pong`.
#[derive(Serialize)]
struct JsPing {
    n: i32,
    at: DateTime,
}

impl EchoEvent for JsPing {
    const TOPIC: &'static str = "js.ping";
}

#[derive(Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
struct JsPong {
    n: i32,
    at: DateTime,
    is_date: bool,
    attempt: i32,
}

impl EchoEvent for JsPong {
    const TOPIC: &'static str = "js.pong";
}

/// An app echo that always fails.
#[derive(Serialize)]
struct JsFail {}

impl EchoEvent for JsFail {
    const TOPIC: &'static str = "js.fail";
}

#[derive(Deserialize)]
struct RustGreet {
    name: String,
}

impl EchoRequest for RustGreet {
    const METHOD: &'static str = "rustGreet";
    type Response = Value;
}

async fn wait_for<F: std::future::Future<Output = bool>>(mut condition: impl FnMut() -> F) -> bool {
    for _ in 0..1000 {
        if condition().await {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    false
}

async fn request(router: &axum::Router, method: &str, serialized_params: &str) -> Value {
    let body = json!({
        "body": {"method": method, "service": "app", "serializedParams": serialized_params, "date": "2026-01-01T00:00:00.000Z"},
        "signature": SIGNATURE,
    });
    let request = Request::post("/echoes-services")
        .header("content-type", "application/json")
        .body(Body::from(serde_json::to_vec(&body).unwrap()))
        .unwrap();
    let response = router.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), 200);
    serde_json::from_slice(&to_bytes(response.into_body(), usize::MAX).await.unwrap()).unwrap()
}

#[tokio::test]
async fn runs_the_apps_echoes_in_node() {
    let client = Client::with_uri_str("mongodb://localhost:3003/?directConnection=true").await.unwrap();
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let name = format!("orionrs_test_echoes_worker_{nanos:x}");
    let database = client.database(&name);
    let url = format!("mongodb://localhost:3003/{name}?directConnection=true");
    let script = format!("{}/tests/js/worker.ts", env!("CARGO_MANIFEST_DIR"));
    let (process, _exited) =
        NodeProcess::start(&Node::command(format!("TEST_MONGO_URL='{url}' bun {script}")), &["echoes"])
            .unwrap();

    let pongs: Arc<Mutex<Vec<(JsPong, i64)>>> = Arc::default();
    let sink = pongs.clone();
    let echoes = Echoes::new()
        .password("test-secret")
        .pulse(
            ConnectOptions::new(database.clone(), "worker")
                .poll_interval(Duration::from_millis(20))
                .discovery_lock_timeout(Duration::from_millis(500)),
        )
        .subscription_defaults(SubscribeOptions {
            offset_reset: Some(OffsetReset::Earliest),
            ..Default::default()
        })
        .event(move |params: JsPong, context: EventContext| {
            sink.lock().unwrap().push((params, context.attempt));
            async { Ok(()) }
        })
        .request(|params: RustGreet| async move {
            Ok(json!({"message": format!("Hi {:?}", params.name)}))
        });
    let publisher = echoes.publisher();
    let (router, handle) = echoes.start(Some(process.client())).await.unwrap();

    let subscriptions = database.collection::<Document>("orionjs.pulse.subscriptions");
    let subscribed = || async {
        subscriptions.count_documents(doc! {"topic": {"$in": ["js.ping", "js.fail"]}}).await.unwrap() == 2
    };
    assert!(wait_for(subscribed).await, "the host consumes the app's echoes");

    let at = DateTime::from_millis(1_785_844_800_123);
    publisher.publish(&JsPing { n: 1, at }).await.unwrap();
    assert!(wait_for(|| async { !pongs.lock().unwrap().is_empty() }).await, "js.ping ran in Node");
    let (pong, attempt) = pongs.lock().unwrap()[0].clone();
    assert_eq!(pong.n, 1);
    assert_eq!(pong.at, at);
    assert!(pong.is_date);
    assert_eq!(pong.attempt, 1);
    assert_eq!(attempt, 1);

    publisher.publish(&JsFail {}).await.unwrap();
    let deliveries = database.collection::<Document>("orionjs.pulse.deliveries");
    let dead = || async {
        deliveries.find_one(doc! {"topic": "js.fail", "status": "v2-error"}).await.unwrap().is_some()
    };
    assert!(wait_for(dead).await);
    let failed = deliveries.find_one(doc! {"topic": "js.fail"}).await.unwrap().unwrap();
    let error = failed.get_document("error").unwrap();
    assert_eq!(error.get_str("name").unwrap(), "Error");
    assert_eq!(error.get_str("message").unwrap(), "JS handler failed");
    assert!(error.get_str("stack").unwrap().contains("JS handler failed"));

    let answer =
        request(&router, "jsGreet", r#"{"name":"Ada","at":new Date("2026-08-04T12:00:00.123Z")}"#).await;
    assert_eq!(
        answer,
        json!({"result": r#"{"message":"Hello Ada from JS","at":new Date("2026-08-04T12:00:00.123Z")}"#})
    );
    let answer = request(&router, "rustGreet", r#"{"name":"Ada"}"#).await;
    assert_eq!(answer, json!({"result": r#"{"message":"Hi \"Ada\""}"#}));

    handle.stop().await;
    process.stop().await;
    assert!(name.starts_with("orionrs_test_"));
    database.drop().await.unwrap();
}
