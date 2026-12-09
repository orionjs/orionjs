//! Dates and ids between Rust and the JS echoes serializer (`tests/js/types.ts`, run with bun):
//! an `orionrs_mongo::date` and a bare `bson::DateTime` are a JS `Date`, a `uuid::Uuid` a
//! string, both ways.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::process::Stdio;

use orionrs_echoes::js::{from_js_bson, parse, to_js_string};
use orionrs_echoes::orionrs_pulse::bson::DateTime;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::io::AsyncWriteExt;

#[derive(Serialize, Deserialize, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
struct Shipment {
    #[serde(with = "orionrs_mongo::date")]
    shipped_at: DateTime,
    #[serde(default, with = "orionrs_mongo::date::option")]
    delivered_at: Option<DateTime>,
    at: DateTime,
    id: uuid::Uuid,
}

fn shipment() -> Shipment {
    let at = DateTime::from_millis(1_785_844_800_123);
    let id = uuid::Uuid::parse_str("00112233-4455-6677-8899-aabbccddeeff").unwrap();
    Shipment { shipped_at: at, delivered_at: Some(at), at, id }
}

/// What JS reads of each text: the types of its properties and the text it writes back.
async fn read_in_js(texts: &[String]) -> Vec<Value> {
    let script = format!("{}/tests/js/types.ts", env!("CARGO_MANIFEST_DIR"));
    let mut child = tokio::process::Command::new("bun")
        .arg(script)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("bun");
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(serde_json::to_string(texts).unwrap().as_bytes()).await.unwrap();
    drop(stdin);
    let output = child.wait_with_output().await.unwrap();
    assert!(output.status.success());
    serde_json::from_slice(&output.stdout).unwrap()
}

#[tokio::test]
async fn js_reads_dates_as_dates_and_rust_reads_them_back() {
    let text = to_js_string(&shipment()).unwrap();
    assert_eq!(
        text,
        r#"{"shippedAt":new Date("2026-08-04T12:00:00.123Z"),"deliveredAt":new Date("2026-08-04T12:00:00.123Z"),"at":new Date("2026-08-04T12:00:00.123Z"),"id":"00112233-4455-6677-8899-aabbccddeeff"}"#
    );
    // JSON (GraphQL and HTTP answers) keeps the ISO string.
    let json = serde_json::to_value(shipment()).unwrap();
    assert_eq!(json["shippedAt"], "2026-08-04T12:00:00.123Z");
    assert_eq!(json["id"], "00112233-4455-6677-8899-aabbccddeeff");

    let read = read_in_js(&[text]).await;
    let types = json!({"shippedAt": "Date", "deliveredAt": "Date", "at": "Date", "id": "string"});
    assert_eq!(read[0]["types"], types);
    let from_js = parse(read[0]["serialized"].as_str().unwrap()).unwrap();
    assert_eq!(from_js_bson::<Shipment>(from_js).unwrap(), shipment());
}

/// Params written by JS with the date as an ISO string, and without the optional date.
#[test]
fn reads_iso_strings_from_js() {
    let text = r#"{"shippedAt":"2026-08-04T12:00:00.123Z","deliveredAt":undefined,"at":new Date("2026-08-04T12:00:00.123Z"),"id":"00112233-4455-6677-8899-aabbccddeeff"}"#;
    let expected = Shipment { delivered_at: None, ..shipment() };
    assert_eq!(from_js_bson::<Shipment>(parse(text).unwrap()).unwrap(), expected);
}
