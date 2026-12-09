use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::TryStreamExt;
use orionrs_pulse::bson::{Document, doc};
use orionrs_pulse::mongodb::{Client, Database};
use orionrs_pulse::{ConnectOptions, OffsetReset, SubscribeOptions};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::StubNode;
use crate::node::NodeHost;
use crate::{BatchItem, EchoEvent, Echoes, EchoesHandle, EventContext, EventOptions};

async fn test_database(label: &str) -> Database {
    let client = Client::with_uri_str("mongodb://localhost:3003/?directConnection=true").await.unwrap();
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    client.database(&format!("orionrs_test_echoes_{label}_{nanos:x}"))
}

async fn drop_database(database: Database) {
    assert!(database.name().starts_with("orionrs_test_"));
    database.drop().await.unwrap();
}

async fn wait_for(mut condition: impl FnMut() -> bool) -> bool {
    for _ in 0..500 {
        if condition() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    false
}

fn pulse(database: &Database) -> ConnectOptions {
    ConnectOptions::new(database.clone(), "billing")
        .poll_interval(Duration::from_millis(20))
        .lock_timeout(Duration::from_millis(1000))
        .discovery_lock_timeout(Duration::from_millis(500))
}

fn earliest() -> SubscribeOptions {
    SubscribeOptions { offset_reset: Some(OffsetReset::Earliest), ..Default::default() }
}

#[derive(Deserialize, Debug, PartialEq)]
struct Order {
    id: i32,
}

impl EchoEvent for Order {
    const TOPIC: &'static str = "shared.topic";
}

#[derive(Deserialize, Debug, PartialEq)]
struct BatchOrder {
    id: i32,
}

impl EchoEvent for BatchOrder {
    const TOPIC: &'static str = "rust.batch";
}

#[derive(Serialize, Deserialize)]
struct Ping {}

impl EchoEvent for Ping {
    const TOPIC: &'static str = "topic";
}

#[derive(Deserialize)]
struct Request {}

impl crate::EchoRequest for Request {
    const METHOD: &'static str = "a";
    type Response = ();
}

fn node_manifest(topics: &[&str]) -> Value {
    let events: Vec<Value> = topics
        .iter()
        .map(|topic| match *topic {
            "node.batch" => json!({"topic": topic, "receiverMode": "batch", "batchSize": 10}),
            "node.single" => json!({"topic": topic, "receiverMode": "single", "batchSize": 1, "attemptsBeforeDeadLetter": 1}),
            _ => json!({"topic": topic, "receiverMode": "single", "batchSize": 1}),
        })
        .collect();
    json!({
        "handlerPath": "/echoes-services",
        "requests": [],
        "events": events,
        "pulse": {
            "consumerGroup": "billing",
            "subscription": {"offsetReset": "earliest", "retryDelayMs": 10},
        },
    })
}

fn handle_pulse(handle: &EchoesHandle) -> &orionrs_pulse::Pulse {
    handle.pulse.as_ref().unwrap()
}

#[tokio::test]
async fn consumes_rust_echoes_and_delivers_the_rest_to_node() {
    let database = test_database("node").await;
    let rust_orders: Arc<Mutex<Vec<(i32, i64)>>> = Arc::default();
    let rust_batches: Arc<Mutex<Vec<Vec<i32>>>> = Arc::default();
    let (orders, batches) = (rust_orders.clone(), rust_batches.clone());
    let echoes = Echoes::new()
        .pulse(pulse(&database))
        .subscription_defaults(earliest())
        .event(move |order: Order, context: EventContext| {
            orders.lock().unwrap().push((order.id, context.attempt));
            async { Ok(()) }
        })
        .batch_event(50, EventOptions::default(), move |items: Vec<BatchItem<BatchOrder>>| {
            batches.lock().unwrap().push(items.iter().map(|item| item.params.id).collect());
            async { Ok(()) }
        });
    let publisher = echoes.publisher();
    let node = StubNode::new();
    node.set_echoes_manifest(1, &node_manifest(&["node.single", "node.batch", "shared.topic"]));
    let (_, handle) = echoes.start_with(Some(node.clone() as Arc<dyn NodeHost>)).await.unwrap();
    let pulse = handle_pulse(&handle).clone();
    assert!(wait_for(|| pulse.subscriptions().len() == 4).await);

    publisher.publish_to("shared.topic", json!({"id": 1})).await.unwrap();
    publisher.publish_to("node.single", json!({"id": 2})).await.unwrap();
    publisher.publish_to("node.single", json!({"id": 3, "fail": true})).await.unwrap();
    for id in 4..7 {
        publisher.publish_to("node.batch", json!({"id": id})).await.unwrap();
        publisher.publish_to("rust.batch", json!({"id": id})).await.unwrap();
    }

    assert!(wait_for(|| rust_orders.lock().unwrap().len() == 1).await);
    assert_eq!(*rust_orders.lock().unwrap(), vec![(1, 1)]);
    assert!(wait_for(|| rust_batches.lock().unwrap().concat().len() == 3).await);
    assert_eq!(rust_batches.lock().unwrap().concat(), vec![4, 5, 6]);

    // node.single: one success, and one failure retried once (attemptsBeforeDeadLetter: 1).
    let deliveries = || node.delivered();
    assert!(
        wait_for(|| deliveries().iter().filter(|body| body["topic"] == "node.single").count() == 3).await
    );
    assert!(wait_for(|| deliveries().iter().any(|body| body["topic"] == "node.batch")).await);
    let delivered = deliveries();
    assert!(delivered.iter().all(|body| body["topic"] != "shared.topic"), "the Rust echo wins");
    let single = delivered.iter().find(|body| body["topic"] == "node.single").unwrap();
    let event = &single["events"][0];
    assert_eq!(event["data"], json!({"params": {"id": {"$numberLong": "2"}}}));
    assert_eq!(event["attempt"], json!({"$numberInt": "1"}));
    assert_eq!(event["consumerGroup"], "billing");
    assert_eq!(event["publisher"], "billing");
    assert!(event["createdAt"]["$date"]["$numberLong"].is_string());
    let batch_ids: Vec<Value> = delivered
        .iter()
        .filter(|body| body["topic"] == "node.batch")
        .flat_map(|body| body["events"].as_array().unwrap().clone())
        .map(|event| event["data"]["params"]["id"].clone())
        .collect();
    assert_eq!(
        batch_ids,
        vec![json!({"$numberLong": "4"}), json!({"$numberLong": "5"}), json!({"$numberLong": "6"})]
    );

    let deliveries_collection = database.collection::<Document>("orionjs.pulse.deliveries");
    let failed = || async {
        deliveries_collection.find_one(doc! {"topic": "node.single", "status": "v2-error"}).await.unwrap()
    };
    let mut dead = None;
    for _ in 0..200 {
        dead = failed().await;
        if dead.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let dead = dead.expect("dead-lettered delivery");
    assert_eq!(dead.get_i32("finalAttempt").unwrap(), 2);
    assert_eq!(
        dead.get_document("error").unwrap(),
        &doc! {
            "code": "handler_error",
            "name": "UserError",
            "message": "Payment declined",
            "stack": "UserError: Payment declined\n    at resolve",
        }
    );

    // The app drops an echo: the host stops consuming it.
    node.set_echoes_manifest(2, &node_manifest(&["node.batch"]));
    assert!(wait_for(|| !pulse.subscriptions().iter().any(|info| info.topic == "node.single")).await);
    assert_eq!(pulse.subscriptions().len(), 3);

    handle.stop().await;
    let subscriptions: Vec<Document> = database
        .collection::<Document>("orionjs.pulse.subscriptions")
        .find(doc! {"discoveryLockToken": {"$exists": true}})
        .await
        .unwrap()
        .try_collect()
        .await
        .unwrap();
    assert!(subscriptions.is_empty(), "leases are released on stop");
    drop_database(database).await;
}

#[tokio::test]
async fn requires_pulse_for_events_and_publishing() {
    let echoes = Echoes::new().event(|_: Ping, _| async { Ok(()) });
    assert!(echoes.start(None).await.is_err());

    let echoes = Echoes::new();
    let publisher = echoes.publisher();
    let (_, handle) = echoes.start(None).await.unwrap();
    assert!(publisher.publish(&Ping {}).await.is_err());
    handle.stop().await;
}

#[tokio::test]
async fn retries_failed_subscriptions_and_keeps_attempts_while_node_is_down() {
    let database = test_database("retry").await;
    // A persisted configuration the app's echo conflicts with (same version, other retries).
    let other = orionrs_pulse::Pulse::connect(pulse(&database)).await.unwrap();
    let conflicting = SubscribeOptions { max_retries: Some(9), ..earliest() };
    other
        .subscribe("node.retry", conflicting, |_| async { Ok::<_, orionrs_pulse::HandlerError>(()) })
        .await
        .unwrap();
    other.close().await;

    let node = StubNode::new();
    node.set_echoes_manifest(
        1,
        &json!({
            "events": [
                {"topic": "node.retry", "receiverMode": "single", "batchSize": 1},
                {"topic": "node.down", "receiverMode": "single", "batchSize": 1},
            ],
            "pulse": {"consumerGroup": "billing", "subscription": {"offsetReset": "earliest", "delivery": "at-most-once"}},
        }),
    );
    let echoes = Echoes::new().pulse(pulse(&database));
    assert!(echoes.has_pulse());
    let publisher = echoes.publisher();
    let (_, handle) = echoes.start_with(Some(node.clone() as Arc<dyn NodeHost>)).await.unwrap();
    let pulse = handle_pulse(&handle).clone();
    assert!(wait_for(|| pulse.subscriptions().iter().any(|info| info.topic == "node.down")).await);
    assert!(!pulse.subscriptions().iter().any(|info| info.topic == "node.retry"));

    // The conflict goes away without a manifest change: the host subscribes on its next retry.
    let subscriptions = database.collection::<Document>("orionjs.pulse.subscriptions");
    subscriptions.delete_one(doc! {"topic": "node.retry"}).await.unwrap();
    assert!(wait_for(|| pulse.subscriptions().iter().any(|info| info.topic == "node.retry")).await);

    // Node is unavailable twice: at-most-once, yet the event is delivered once Node is back.
    publisher.publish_to("node.down", json!({"unavailable": true})).await.unwrap();
    assert!(wait_for(|| node.delivered().iter().any(|body| body["topic"] == "node.down")).await);
    let deliveries = database.collection::<Document>("orionjs.pulse.deliveries");
    let mut delivery = None;
    for _ in 0..200 {
        delivery = deliveries.find_one(doc! {"topic": "node.down", "status": "v2-success"}).await.unwrap();
        if delivery.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let delivery = delivery.expect("delivered after Node came back");
    assert_eq!(delivery.get_i32("finalAttempt").unwrap(), 1);
    assert_eq!(delivery.get_array("attempts").unwrap().len(), 1);
    assert_eq!(node.unavailable_answers.load(std::sync::atomic::Ordering::SeqCst), 3);

    // The app answers "not started" (its manifest no longer has the echo): no attempt is used.
    let stale = publisher.publish_to("node.down", json!({"stale": true})).await.unwrap();
    let mut delivery = None;
    for _ in 0..200 {
        delivery = deliveries.find_one(doc! {"eventId": &stale.id, "status": "v2-success"}).await.unwrap();
        if delivery.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let delivery = delivery.expect("delivered after the stale answer");
    assert_eq!(delivery.get_i32("finalAttempt").unwrap(), 1);
    assert_eq!(delivery.get_array("attempts").unwrap().len(), 1);
    assert_eq!(node.stale_answers.load(std::sync::atomic::Ordering::SeqCst), 2);

    handle.stop().await;
    drop_database(database).await;
}

#[test]
fn reports_whether_it_has_pulse() {
    assert!(!Echoes::new().request(|_: Request| async { Ok(()) }).has_pulse());
}

#[test]
fn decodes_events_without_params() {
    #[derive(Deserialize, Debug, PartialEq)]
    struct Empty {}

    #[derive(Deserialize, Debug, PartialEq)]
    struct Unit;

    assert_eq!(crate::echo::decode_params::<Empty>("a", None).unwrap(), Empty {});
    assert_eq!(crate::echo::decode_params::<Unit>("a", None).unwrap(), Unit);
    let unit = crate::echo::decode_params::<Unit>("a", Some(&orionrs_pulse::bson::Bson::Null)).unwrap();
    assert_eq!(unit, Unit);
    assert!(crate::echo::decode_params::<Unit>("a", Some(&doc! {"a": 1}.into())).is_err());
}

/// The names an app registers, for a contract test against the Orionjs app's echoes.
#[test]
fn lists_the_registered_echoes() {
    let echoes = Echoes::new()
        .event(|_: Order, _| async { Ok(()) })
        .event(|_: Ping, _| async { Ok(()) })
        .request(|_: Request| async { Ok(()) });
    assert_eq!(echoes.event_names(), ["shared.topic", "topic"]);
    assert_eq!(echoes.request_names(), [<Request as crate::EchoRequest>::METHOD]);
}
