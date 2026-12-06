//! Rust Pulse against the JS package (packages/pulse/dist, run with bun): events published
//! by one are consumed by the other, and both can share a consumer group.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::collections::HashSet;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::{TestDatabase, wait_for};
use orionrs_pulse::bson::{DateTime, doc};
use orionrs_pulse::{HandlerError, OffsetReset, Pulse, ReceivedEvent, SubscribeOptions};
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;

fn script() -> String {
    format!("{}/tests/js/pulse-compat.ts", env!("CARGO_MANIFEST_DIR"))
}

fn js(test: &TestDatabase, args: &[&str]) -> Command {
    let mut command = Command::new("bun");
    command.arg(script()).arg(args[0]).arg(test.url()).arg(&test.name).args(&args[1..]);
    command.stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    command
}

async fn run_js(test: &TestDatabase, args: &[&str]) -> Value {
    let output = js(test, args).output().await.expect("bun");
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let stdout = String::from_utf8(output.stdout).unwrap();
    serde_json::from_str(stdout.lines().last().unwrap()).unwrap()
}

fn earliest() -> SubscribeOptions {
    SubscribeOptions { offset_reset: Some(OffsetReset::Earliest), ..Default::default() }
}

#[tokio::test]
async fn rust_consumes_events_published_by_js() {
    let test = TestDatabase::new("js_to_rust").await;
    let published = run_js(&test, &["publish", "js-orders", "order.created", "5"]).await;

    let pulse = Pulse::connect(test.options("rust-billing")).await.unwrap();
    let received: Arc<Mutex<Vec<ReceivedEvent>>> = Arc::default();
    let sink = received.clone();
    pulse
        .subscribe("order.created", earliest(), move |event| {
            sink.lock().unwrap().push(event);
            async { Ok::<_, HandlerError>(()) }
        })
        .await
        .unwrap();
    assert!(wait_for(Duration::from_secs(10), || async { received.lock().unwrap().len() == 5 }).await);

    let events = received.lock().unwrap().clone();
    let ids: Vec<Value> = events.iter().map(|event| Value::from(event.id.clone())).collect();
    assert_eq!(Value::from(ids), published);
    let first = &events[1];
    assert_eq!(first.publisher.as_deref(), Some("js-orders"));
    assert_eq!(first.headers.as_ref().unwrap()["source"], "js");
    let params = first.data.as_document().unwrap().get_document("params").unwrap();
    assert_eq!(params.get_i32("index").unwrap(), 1);
    assert_eq!(
        params.get_datetime("at").unwrap(),
        &DateTime::parse_rfc3339_str("2026-01-02T03:04:05.001Z").unwrap()
    );

    pulse.close().await;
    test.drop().await;
}

#[tokio::test]
async fn js_consumes_events_published_by_rust() {
    let test = TestDatabase::new("rust_to_js").await;
    let pulse = Pulse::connect(test.options("rust-orders")).await.unwrap();
    let mut ids = Vec::new();
    for index in 0..4 {
        let at = DateTime::from_millis(1_767_323_045_000 + index);
        let headers = [("source".to_string(), "rust".to_string())].into();
        let event = pulse
            .publish_with_headers(
                "order.created",
                doc! {"params": {"index": i32::try_from(index).unwrap(), "at": at}},
                Some(headers),
            )
            .await
            .unwrap();
        ids.push(event.id);
    }
    pulse.close().await;

    for receiver in ["single", "batch"] {
        let group = format!("js-{receiver}");
        let received = run_js(&test, &["consume", &group, "order.created", "4", receiver]).await;
        let received = received.as_array().unwrap();
        assert_eq!(received.len(), 4, "{receiver}");
        let received_ids: Vec<&str> = received.iter().map(|event| event["id"].as_str().unwrap()).collect();
        assert_eq!(received_ids, ids);
        assert_eq!(received[2]["index"], 2);
        assert_eq!(received[2]["at"], "2026-01-02T03:04:05.002Z");
        assert_eq!(received[2]["publisher"], "rust-orders");
        assert_eq!(received[2]["headers"]["source"], "rust");
        assert_eq!(received[2]["attempt"], 1);
    }
    test.drop().await;
}

#[tokio::test]
async fn js_and_rust_consumers_share_a_group_without_double_processing() {
    let test = TestDatabase::new("mixed_group").await;
    let pulse = Pulse::connect(test.options("mixed")).await.unwrap();
    let seen: Arc<Mutex<Vec<String>>> = Arc::default();
    let sink = seen.clone();
    pulse
        .subscribe("work", SubscribeOptions::default(), move |event: ReceivedEvent| {
            let sink = sink.clone();
            async move {
                tokio::time::sleep(Duration::from_millis(5)).await;
                sink.lock().unwrap().push(event.id);
                Ok::<_, HandlerError>(())
            }
        })
        .await
        .unwrap();

    let mut child = js(&test, &["consume-for", "mixed", "work", "5000"]).spawn().unwrap();
    let mut stderr = BufReader::new(child.stderr.take().unwrap()).lines();
    while let Some(line) = stderr.next_line().await.unwrap() {
        if line.contains("subscribed") {
            break;
        }
    }

    let mut published = HashSet::new();
    for index in 0..60 {
        published.insert(pulse.publish("work", doc! {"index": index}).await.unwrap().id);
        if index % 10 == 0 {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
    let output = child.wait_with_output().await.unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    let js_ids: Vec<String> = serde_json::from_str(stdout.lines().last().unwrap()).unwrap();
    assert!(
        wait_for(Duration::from_secs(5), || async { seen.lock().unwrap().len() + js_ids.len() >= 60 }).await
    );
    tokio::time::sleep(Duration::from_millis(200)).await;

    let rust_ids = seen.lock().unwrap().clone();
    println!("rust processed {}, js processed {}", rust_ids.len(), js_ids.len());
    let all: HashSet<String> = rust_ids.iter().chain(js_ids.iter()).cloned().collect();
    assert_eq!(rust_ids.len() + js_ids.len(), 60, "an event was processed twice");
    assert_eq!(all, published);

    pulse.close().await;
    test.drop().await;
}
