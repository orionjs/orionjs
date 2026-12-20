use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::TryStreamExt;
use orionrs_pulse::bson::{Document, doc};
use orionrs_pulse::mongodb::{Client, Database};
use orionrs_pulse::{ConnectOptions, OffsetReset, SubscribeOptions};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::{BatchItem, EchoEvent, Echoes, EchoesHandle, EventContext, EventOptions};

pub(super) async fn test_database(label: &str) -> Database {
    let client = Client::with_uri_str("mongodb://localhost:3003/?directConnection=true").await.unwrap();
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    client.database(&format!("orionrs_test_echoes_{label}_{nanos:x}"))
}

pub(super) async fn drop_database(database: Database) {
    assert!(database.name().starts_with("orionrs_test_"));
    database.drop().await.unwrap();
}

pub(super) async fn wait_for(mut condition: impl FnMut() -> bool) -> bool {
    for _ in 0..500 {
        if condition() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    false
}

pub(super) fn pulse(database: &Database) -> ConnectOptions {
    ConnectOptions::new(database.clone(), "billing")
        .poll_interval(Duration::from_millis(20))
        .lock_timeout(Duration::from_millis(1000))
        .discovery_lock_timeout(Duration::from_millis(500))
}

pub(super) fn earliest() -> SubscribeOptions {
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

fn handle_pulse(handle: &EchoesHandle) -> &orionrs_pulse::Pulse {
    handle.pulse.as_ref().unwrap()
}

#[tokio::test]
async fn consumes_its_event_echoes() {
    let database = test_database("events").await;
    let rust_orders: Arc<Mutex<Vec<(i32, i64)>>> = Arc::default();
    let rust_batches: Arc<Mutex<Vec<Vec<i32>>>> = Arc::default();
    let (orders, batches) = (rust_orders.clone(), rust_batches.clone());
    let echoes = Echoes::new()
        .pulse(pulse(&database))
        .subscription_defaults(earliest())
        .bson_event(move |order: Order, context: EventContext| {
            orders.lock().unwrap().push((order.id, context.attempt));
            async { Ok(()) }
        })
        .bson_batch_event(50, EventOptions::default(), move |items: Vec<BatchItem<BatchOrder>>| {
            batches.lock().unwrap().push(items.iter().map(|item| item.params.id).collect());
            async { Ok(()) }
        });
    let publisher = echoes.publisher();
    let (_, handle) = echoes.start().await.unwrap();
    let pulse = handle_pulse(&handle).clone();
    assert!(wait_for(|| pulse.subscriptions().len() == 2).await);

    publisher.publish_to("shared.topic", json!({"id": 1})).await.unwrap();
    for id in 4..7 {
        publisher.publish_to("rust.batch", json!({"id": id})).await.unwrap();
    }

    assert!(wait_for(|| rust_orders.lock().unwrap().len() == 1).await);
    assert_eq!(*rust_orders.lock().unwrap(), vec![(1, 1)]);
    assert!(wait_for(|| rust_batches.lock().unwrap().concat().len() == 3).await);
    assert_eq!(rust_batches.lock().unwrap().concat(), vec![4, 5, 6]);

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

#[derive(Serialize, Deserialize, Debug, PartialEq, Clone)]
#[serde(rename_all = "camelCase")]
struct OrderShipped {
    #[serde(with = "orionrs_mongo::date")]
    shipped_at: orionrs_pulse::bson::DateTime,
    at: orionrs_pulse::bson::DateTime,
    id: uuid::Uuid,
}

impl EchoEvent for OrderShipped {
    const TOPIC: &'static str = "order.shipped";
}

/// Params are stored as JS publishes them: both dates are dates (a JS `Date`) and a `Uuid` is
/// a string.
#[tokio::test]
async fn publishes_dates_as_dates() {
    let database = test_database("dates").await;
    let received: Arc<Mutex<Vec<OrderShipped>>> = Arc::default();
    let sink = received.clone();
    let echoes = Echoes::new().pulse(pulse(&database)).subscription_defaults(earliest()).bson_event(move |shipped: OrderShipped, _| {
        sink.lock().unwrap().push(shipped);
        async { Ok(()) }
    });
    let publisher = echoes.publisher();
    let (_, handle) = echoes.start().await.unwrap();
    let at = orionrs_pulse::bson::DateTime::from_millis(1_785_844_800_123);
    let id = uuid::Uuid::parse_str("00112233-4455-6677-8899-aabbccddeeff").unwrap();
    let shipped = OrderShipped { shipped_at: at, at, id };
    publisher.publish_bson(&shipped).await.unwrap();

    assert!(wait_for(|| received.lock().unwrap().len() == 1).await);
    assert_eq!(received.lock().unwrap()[0], shipped);
    let event = database.collection::<Document>("orionjs.pulse.events").find_one(doc! {}).await.unwrap().unwrap();
    let expected = doc! {"shippedAt": at, "at": at, "id": "00112233-4455-6677-8899-aabbccddeeff"};
    assert_eq!(event.get_document("data").unwrap(), &doc! {"params": expected});
    handle.stop().await;
    drop_database(database).await;
}

#[tokio::test]
async fn requires_pulse_for_events_and_publishing() {
    let echoes = Echoes::new().bson_event(|_: Ping, _| async { Ok(()) });
    assert!(echoes.start().await.is_err());

    let echoes = Echoes::new();
    let publisher = echoes.publisher();
    let (_, handle) = echoes.start().await.unwrap();
    assert!(publisher.publish_bson(&Ping {}).await.is_err());
    handle.stop().await;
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
        .bson_event(|_: Order, _| async { Ok(()) })
        .bson_event(|_: Ping, _| async { Ok(()) })
        .json_request(|_: Request| async { Ok(()) });
    assert_eq!(echoes.event_names(), ["shared.topic", "topic"]);
    assert_eq!(echoes.request_names(), [<Request as crate::EchoRequest>::METHOD]);
}
