#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::{TestDatabase, wait_for};
use orionrs_pulse::bson::oid::ObjectId;
use orionrs_pulse::bson::spec::BinarySubtype;
use orionrs_pulse::bson::{Binary, Bson, DateTime, Document, Regex, Timestamp, doc};
use orionrs_pulse::{HandlerError, OffsetReset, Pulse, ReceivedEvent, SubscribeOptions};

fn earliest() -> SubscribeOptions {
    SubscribeOptions { offset_reset: Some(OffsetReset::Earliest), ..Default::default() }
}

type Received = Arc<Mutex<Vec<ReceivedEvent>>>;
type Ready = std::future::Ready<Result<(), HandlerError>>;

/// A handler that records the events it receives.
fn collector() -> (Received, impl Fn(ReceivedEvent) -> Ready + Clone) {
    let received = Received::default();
    let sink = received.clone();
    (received, move |event| {
        sink.lock().unwrap().push(event);
        std::future::ready(Ok(()))
    })
}

async fn deliveries(test: &TestDatabase) -> Vec<Document> {
    use futures_util::TryStreamExt;
    test.database
        .collection::<Document>("orionjs.pulse.deliveries")
        .find(doc! {})
        .await
        .unwrap()
        .try_collect()
        .await
        .unwrap()
}

#[tokio::test]
async fn publishes_and_consumes_events() {
    let test = TestDatabase::new("basic").await;
    let pulse = Pulse::connect(test.options("billing")).await.unwrap();
    let (received, handler) = collector();
    pulse.subscribe("order.created", earliest(), handler).await.unwrap();

    let mut published = Vec::new();
    for index in 0..3 {
        let event = pulse.publish("order.created", doc! {"params": {"index": index}}).await.unwrap();
        published.push(event.id);
    }
    assert!(wait_for(Duration::from_secs(10), || async { received.lock().unwrap().len() == 3 }).await);

    let events = received.lock().unwrap().clone();
    assert_eq!(events.iter().map(|event| event.id.clone()).collect::<Vec<_>>(), published);
    assert_eq!(events[1].data, doc! {"params": {"index": 1}}.into());
    assert_eq!(events[0].attempt, 1);
    assert_eq!(events[0].consumer_group, "billing");
    assert_eq!(events[0].publisher.as_deref(), Some("billing"));

    assert!(
        wait_for(Duration::from_secs(5), || async {
            let deliveries = deliveries(&test).await;
            deliveries.len() == 3
                && deliveries.iter().all(|delivery| delivery.get_str("status") == Ok("v2-success"))
        })
        .await
    );
    let subscriptions = pulse.subscriptions();
    assert_eq!(subscriptions[0].topic, "order.created");
    assert_eq!(subscriptions[0].max_retries, 3);

    pulse.close().await;
    test.drop().await;
}

#[derive(serde::Serialize, serde::Deserialize, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
struct OrderShipped {
    #[serde(with = "orionrs_mongo::date")]
    shipped_at: DateTime,
    id: ObjectId,
}

/// Data is written as the driver writes documents: an `orionrs_mongo::date` is a BSON date (a
/// JS `Date` for a JS subscriber), and a document of `Bson` values is stored as it is. Data
/// published by orionrs 5.2, with the date as an ISO string, still reads.
#[tokio::test]
async fn stores_mongo_dates_as_dates() {
    let test = TestDatabase::new("dates").await;
    let pulse = Pulse::connect(test.options("billing")).await.unwrap();
    let events = test.database.collection::<Document>("orionjs.pulse.events");
    let at = DateTime::from_millis(1_785_844_800_123);
    let id = ObjectId::parse_str("65f1c0ffee0000000000abcd").unwrap();

    let shipped = OrderShipped { shipped_at: at, id };
    let published = pulse.publish("order.shipped", &shipped).await.unwrap();
    let expected = doc! {"shippedAt": at, "id": id};
    assert_eq!(published.data, Bson::Document(expected.clone()));
    let stored = events.find_one(doc! {"_id": &published.id}).await.unwrap().unwrap();
    assert_eq!(stored.get_document("data").unwrap(), &expected);

    let raw = doc! {
        "date": at,
        "id": id,
        "binary": Binary { subtype: BinarySubtype::Uuid, bytes: vec![7; 16] },
        "bytes": Binary { subtype: BinarySubtype::Generic, bytes: vec![1, 2] },
        "regex": Regex { pattern: "a".into(), options: "i".into() },
        "undefined": Bson::Undefined,
        "long": 9_007_199_254_740_993_i64,
        "query": {"$set": {"a": 1}},
        "list": [1, "two", {"nested": at}],
    };
    let published = pulse.publish("order.shipped", &raw).await.unwrap();
    let stored = events.find_one(doc! {"_id": &published.id}).await.unwrap().unwrap();
    assert_eq!(stored.get_document("data").unwrap(), &raw);

    let (received, handler) = collector();
    pulse.publish("order.shipped", doc! {"shippedAt": "2026-08-04T12:00:00.123Z", "id": id}).await.unwrap();
    pulse.subscribe("order.shipped", earliest(), handler).await.unwrap();
    assert!(wait_for(Duration::from_secs(10), || async { received.lock().unwrap().len() == 3 }).await);
    let events = received.lock().unwrap().clone();
    assert_eq!(events[0].data_as::<OrderShipped>().unwrap(), shipped);
    assert_eq!(events[2].data_as::<OrderShipped>().unwrap(), shipped);

    pulse.close().await;
    test.drop().await;
}

#[tokio::test]
async fn close_shuts_down_only_the_client_pulse_made() {
    let test = TestDatabase::new("shutdown").await;
    let pulse = Pulse::connect(test.options("billing")).await.unwrap();
    pulse.close().await;
    assert!(test.database.list_collection_names().await.is_ok(), "the service's client stays open");

    let options = orionrs_pulse::ConnectOptions::from_url(test.url(), "billing");
    let pulse = Pulse::connect(options).await.unwrap();
    pulse.publish("order.created", doc! {}).await.unwrap();
    pulse.close().await;
    assert!(pulse.publish("order.created", doc! {}).await.is_err(), "Pulse's own client is shut down");
    test.drop().await;
}

#[tokio::test]
async fn latest_offset_skips_old_events_and_unsubscribe_stops() {
    let test = TestDatabase::new("latest").await;
    let pulse = Pulse::connect(test.options("billing")).await.unwrap();
    pulse.publish("old", doc! {"params": {}}).await.unwrap();
    let (received, handler) = collector();
    let subscription = pulse.subscribe("old", SubscribeOptions::default(), handler).await.unwrap();
    let fresh = pulse.publish("old", doc! {"params": {"fresh": true}}).await.unwrap();
    assert!(wait_for(Duration::from_secs(10), || async { received.lock().unwrap().len() == 1 }).await);
    assert_eq!(received.lock().unwrap()[0].id, fresh.id);

    subscription.unsubscribe().await;
    pulse.publish("old", doc! {"params": {}}).await.unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(received.lock().unwrap().len(), 1);

    pulse.close().await;
    test.drop().await;
}

#[tokio::test]
async fn delivers_batches() {
    let test = TestDatabase::new("batch").await;
    let pulse = Pulse::connect(test.options("billing")).await.unwrap();
    for index in 0..5 {
        pulse.publish("invoice.created", doc! {"params": {"index": index}}).await.unwrap();
    }
    let batches: Arc<Mutex<Vec<Vec<i32>>>> = Arc::default();
    let sink = batches.clone();
    pulse
        .subscribe_batch("invoice.created", earliest(), 10, move |events: Vec<ReceivedEvent>| {
            let indexes = events
                .iter()
                .map(|event| {
                    event
                        .data
                        .as_document()
                        .unwrap()
                        .get_document("params")
                        .unwrap()
                        .get_i32("index")
                        .unwrap()
                })
                .collect();
            sink.lock().unwrap().push(indexes);
            async { Ok::<_, HandlerError>(()) }
        })
        .await
        .unwrap();

    assert!(wait_for(Duration::from_secs(10), || async { !batches.lock().unwrap().is_empty() }).await);
    assert_eq!(*batches.lock().unwrap(), vec![vec![0, 1, 2, 3, 4]]);
    let deliveries = deliveries(&test).await;
    assert_eq!(deliveries.len(), 1);
    assert_eq!(deliveries[0].get_array("eventIds").unwrap().len(), 5);

    pulse.close().await;
    test.drop().await;
}

#[tokio::test]
async fn retries_then_dead_letters() {
    let test = TestDatabase::new("retries").await;
    let pulse = Pulse::connect(test.options("billing")).await.unwrap();
    let attempts: Arc<Mutex<Vec<(String, i64)>>> = Arc::default();
    let sink = attempts.clone();
    let options = SubscribeOptions {
        max_retries: Some(2),
        retry_delay_ms: Some(10.0),
        retry_backoff_multiplier: Some(1.5),
        ..earliest()
    };
    pulse
        .subscribe("payment.failed", options, move |event: ReceivedEvent| {
            sink.lock().unwrap().push((event.id.clone(), event.attempt));
            let fail_always = event.data.as_document().unwrap().get_bool("failAlways").unwrap();
            async move {
                if fail_always || event.attempt == 1 {
                    return Err(HandlerError::new("PaymentError", "card declined").with_stack("stack here"));
                }
                Ok(())
            }
        })
        .await
        .unwrap();

    let recovered = pulse.publish("payment.failed", doc! {"failAlways": false}).await.unwrap();
    let dead = pulse.publish("payment.failed", doc! {"failAlways": true}).await.unwrap();

    let deliveries_collection = test.database.collection::<Document>("orionjs.pulse.deliveries");
    let finished = |event_id: String| {
        let deliveries = deliveries_collection.clone();
        async move {
            let delivery = deliveries.find_one(doc! {"eventId": event_id}).await.unwrap();
            delivery
                .filter(|delivery| matches!(delivery.get_str("status"), Ok("v2-success" | "v2-error")))
        }
    };
    assert!(wait_for(Duration::from_secs(10), || async { finished(dead.id.clone()).await.is_some() }).await);
    assert!(
        wait_for(Duration::from_secs(10), || async { finished(recovered.id.clone()).await.is_some() }).await
    );

    let recovered_delivery = finished(recovered.id.clone()).await.unwrap();
    assert_eq!(recovered_delivery.get_str("status").unwrap(), "v2-success");
    assert_eq!(recovered_delivery.get_i32("finalAttempt").unwrap(), 2);

    let dead_delivery = finished(dead.id.clone()).await.unwrap();
    assert_eq!(dead_delivery.get_str("status").unwrap(), "v2-error");
    assert_eq!(dead_delivery.get_i32("finalAttempt").unwrap(), 3);
    let error = dead_delivery.get_document("error").unwrap();
    assert_eq!(
        error,
        &doc! {"code": "handler_error", "name": "PaymentError", "message": "card declined", "stack": "stack here"}
    );
    let history = dead_delivery.get_array("attempts").unwrap();
    assert_eq!(history.len(), 3);
    assert!(dead_delivery.get_datetime("expiresAt").is_ok());
    assert!(!dead_delivery.contains_key("lockToken"));

    let dead_attempts: Vec<i64> = attempts
        .lock()
        .unwrap()
        .iter()
        .filter(|(id, _)| id == &dead.id)
        .map(|(_, attempt)| *attempt)
        .collect();
    assert_eq!(dead_attempts, vec![1, 2, 3]);

    pulse.close().await;
    test.drop().await;
}

#[tokio::test]
#[allow(clippy::manual_assert, reason = "the handler has to panic, like a buggy one would")]
async fn a_panicking_handler_fails_the_attempt() {
    let test = TestDatabase::new("panic").await;
    let pulse = Pulse::connect(test.options("billing")).await.unwrap();
    let options = SubscribeOptions { max_retries: Some(0), ..earliest() };
    pulse
        .subscribe("boom", options, |_event| async {
            if true {
                panic!("kaboom");
            }
            Ok::<_, HandlerError>(())
        })
        .await
        .unwrap();
    pulse.publish("boom", doc! {}).await.unwrap();
    let deliveries_collection = test.database.collection::<Document>("orionjs.pulse.deliveries");
    assert!(
        wait_for(Duration::from_secs(10), || async {
            let delivery = deliveries_collection.find_one(doc! {"status": "v2-error"}).await.unwrap();
            delivery.is_some_and(|delivery| {
                delivery.get_document("error").unwrap().get_str("message") == Ok("Handler panicked: kaboom")
            })
        })
        .await
    );
    pulse.close().await;
    test.drop().await;
}

#[tokio::test]
async fn two_consumers_in_one_group_do_not_double_process() {
    let test = TestDatabase::new("group").await;
    let first = Pulse::connect(test.options("shared")).await.unwrap();
    let second = Pulse::connect(test.options("shared")).await.unwrap();
    let seen: Arc<Mutex<Vec<(u8, String)>>> = Arc::default();
    for (index, pulse) in [(1u8, &first), (2u8, &second)] {
        let sink = seen.clone();
        pulse
            .subscribe("work", earliest(), move |event: ReceivedEvent| {
                let sink = sink.clone();
                async move {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                    sink.lock().unwrap().push((index, event.id));
                    Ok::<_, HandlerError>(())
                }
            })
            .await
            .unwrap();
    }

    let mut published = HashSet::new();
    for index in 0..60 {
        let pulse = if index % 2 == 0 { &first } else { &second };
        published.insert(pulse.publish("work", doc! {"index": index}).await.unwrap().id);
    }
    assert!(wait_for(Duration::from_secs(20), || async { seen.lock().unwrap().len() >= 60 }).await);
    tokio::time::sleep(Duration::from_millis(300)).await;

    let seen = seen.lock().unwrap().clone();
    let ids: HashSet<String> = seen.iter().map(|(_, id)| id.clone()).collect();
    assert_eq!(seen.len(), 60, "an event was processed twice");
    assert_eq!(ids, published);

    first.close().await;
    second.close().await;
    test.drop().await;
}

#[tokio::test]
async fn rejects_a_conflicting_configuration_at_the_same_version() {
    let test = TestDatabase::new("config").await;
    let pulse = Pulse::connect(test.options("billing")).await.unwrap();
    let (_, handler) = collector();
    let subscription = pulse.subscribe("topic", SubscribeOptions::default(), handler.clone()).await.unwrap();
    subscription.unsubscribe().await;

    let changed = SubscribeOptions { max_retries: Some(9), ..Default::default() };
    let error = pulse.subscribe("topic", changed.clone(), handler.clone()).await.err().unwrap();
    assert!(error.to_string().contains("does not match the persisted configuration"), "{error}");

    let upgraded = SubscribeOptions { config_version: Some(1), ..changed };
    let subscription = pulse.subscribe("topic", upgraded, handler).await.unwrap();
    assert_eq!(subscription.info().max_retries, 9);
    assert_eq!(subscription.info().config_version, 1);

    pulse.close().await;
    test.drop().await;
}

#[tokio::test]
async fn reaps_attempts_of_dead_workers_and_retries_them() {
    let test = TestDatabase::new("reaper").await;
    let pulse = Pulse::connect(test.options("billing")).await.unwrap();
    let (received, handler) = collector();
    pulse.subscribe("orphan", SubscribeOptions::default(), handler).await.unwrap();

    // A delivery claimed by a worker that died: processing, with an expired lock.
    let now = DateTime::now();
    let expired = DateTime::from_millis(now.timestamp_millis() - 60_000);
    let event = doc! {
        "_id": "orphan-event",
        "topic": "orphan",
        "data": {"params": {"n": 1}},
        "publisher": "billing",
        "createdAt": now,
        "sequence": Timestamp { time: 1, increment: 1 },
    };
    test.database.collection::<Document>("orionjs.pulse.events").insert_one(event).await.unwrap();
    let delivery = doc! {
        "_id": "orphan-delivery",
        "eventId": "orphan-event",
        "consumerGroup": "billing",
        "topic": "orphan",
        "eventCreatedAt": now,
        "eventSequence": Timestamp { time: 1, increment: 1 },
        "status": "v2-processing",
        "attempt": 1,
        "attemptId": "attempt-1",
        "attemptCreatedAt": expired,
        "nextAttemptAt": expired,
        "startedAt": expired,
        "lockOwner": "dead-worker",
        "lockToken": "dead-token",
        "lockedAt": expired,
        "lockedUntil": expired,
        "heartbeatAt": expired,
        "attempts": [],
        "createdAt": expired,
        "updatedAt": expired,
    };
    let deliveries = test.database.collection::<Document>("orionjs.pulse.deliveries");
    deliveries.insert_one(delivery).await.unwrap();

    assert!(wait_for(Duration::from_secs(15), || async { received.lock().unwrap().len() == 1 }).await);
    assert_eq!(received.lock().unwrap()[0].attempt, 2);
    assert!(
        wait_for(Duration::from_secs(5), || async {
            let delivery = deliveries.find_one(doc! {"_id": "orphan-delivery"}).await.unwrap().unwrap();
            delivery.get_str("status") == Ok("v2-success")
        })
        .await
    );
    let delivery = deliveries.find_one(doc! {"_id": "orphan-delivery"}).await.unwrap().unwrap();
    let history = delivery.get_array("attempts").unwrap();
    let first = history[0].as_document().unwrap();
    assert_eq!(first.get_str("status").unwrap(), "error");
    assert_eq!(first.get_document("error").unwrap().get_str("code").unwrap(), "worker_lost");
    assert_eq!(first.get_str("lockToken").unwrap(), "dead-token");
    assert_eq!(history[1].as_document().unwrap().get_str("status").unwrap(), "success");

    pulse.close().await;
    test.drop().await;
}

#[tokio::test]
async fn records_expired_events_as_terminal() {
    let test = TestDatabase::new("expired").await;
    let pulse = Pulse::connect(test.options("billing")).await.unwrap();
    let (received, handler) = collector();
    pulse.subscribe("gone", earliest(), handler).await.unwrap();
    let now = DateTime::now();
    let delivery = doc! {
        "_id": "gone-delivery",
        "eventId": "missing-event",
        "consumerGroup": "billing",
        "topic": "gone",
        "eventCreatedAt": now,
        "eventSequence": Timestamp { time: 1, increment: 1 },
        "status": "v2-pending",
        "attempt": 0,
        "attemptId": "attempt-1",
        "attemptCreatedAt": now,
        "nextAttemptAt": now,
        "attempts": [],
        "createdAt": now,
        "updatedAt": now,
    };
    let deliveries = test.database.collection::<Document>("orionjs.pulse.deliveries");
    deliveries.insert_one(delivery).await.unwrap();
    assert!(
        wait_for(Duration::from_secs(10), || async {
            let delivery = deliveries.find_one(doc! {"_id": "gone-delivery"}).await.unwrap().unwrap();
            delivery.get_str("status") == Ok("v2-error")
        })
        .await
    );
    let delivery = deliveries.find_one(doc! {"_id": "gone-delivery"}).await.unwrap().unwrap();
    assert_eq!(delivery.get_document("error").unwrap().get_str("code").unwrap(), "event_expired");
    assert_eq!(delivery.get_i32("finalAttempt").unwrap(), 1);
    assert!(received.lock().unwrap().is_empty());

    pulse.close().await;
    test.drop().await;
}

#[tokio::test]
async fn a_handler_that_did_not_start_keeps_its_attempt() {
    let test = TestDatabase::new("not_started").await;
    let pulse = Pulse::connect(test.options("billing")).await.unwrap();
    let calls: Arc<Mutex<Vec<(i64, std::time::Instant)>>> = Arc::default();
    let sink = calls.clone();
    let options = SubscribeOptions { delivery: Some(orionrs_pulse::DeliveryMode::AtMostOnce), ..earliest() };
    pulse
        .subscribe("down", options, move |event: ReceivedEvent| {
            let mut calls = sink.lock().unwrap();
            calls.push((event.attempt, std::time::Instant::now()));
            let first = calls.len() <= 2;
            async move {
                if first {
                    return Err(HandlerError::not_started(
                        "Orionjs is not available",
                        Duration::from_millis(200),
                    ));
                }
                Ok(())
            }
        })
        .await
        .unwrap();
    pulse.publish("down", doc! {}).await.unwrap();

    let deliveries = test.database.collection::<Document>("orionjs.pulse.deliveries");
    assert!(
        wait_for(Duration::from_secs(10), || async {
            let delivery = deliveries.find_one(doc! {"topic": "down"}).await.unwrap();
            delivery.is_some_and(|delivery| delivery.get_str("status") == Ok("v2-success"))
        })
        .await
    );
    let calls = calls.lock().unwrap().clone();
    assert_eq!(calls.iter().map(|(attempt, _)| *attempt).collect::<Vec<_>>(), vec![1, 1, 1]);
    assert!(calls[1].1 - calls[0].1 >= Duration::from_millis(200), "the topic pauses after a failed start");
    let delivery = deliveries.find_one(doc! {"topic": "down"}).await.unwrap().unwrap();
    assert_eq!(delivery.get_i32("finalAttempt").unwrap(), 1);
    assert_eq!(delivery.get_array("attempts").unwrap().len(), 1);

    pulse.close().await;
    test.drop().await;
}
