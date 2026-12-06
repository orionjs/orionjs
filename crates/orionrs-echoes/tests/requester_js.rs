//! The request client against a real Orionjs echoes receiver (`tests/js/requests_server.ts`,
//! run with bun).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::process::Stdio;

use orionrs_core::Error;
use orionrs_echoes::orionrs_pulse::bson::DateTime;
use orionrs_echoes::{EchoRequest, Echoes, Requester};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, BufReader};

#[derive(Serialize)]
struct JsGreet {
    name: String,
    at: DateTime,
}

#[derive(Deserialize, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
struct Greeting {
    message: String,
    at: DateTime,
    is_date: bool,
}

impl EchoRequest for JsGreet {
    const METHOD: &'static str = "jsGreet";
    type Response = Greeting;
}

fn internal_message(error: Error) -> String {
    match error {
        Error::Internal(message) => message,
        error => panic!("expected an internal error, got {error:?}"),
    }
}

async fn requester(port: &str, password: &str) -> Requester {
    let echoes = Echoes::new().password(password).service("app", format!("http://127.0.0.1:{port}/echoes-services"));
    let requester = echoes.requester();
    let _handle = echoes.start(None).await.unwrap();
    requester
}

#[tokio::test]
async fn calls_a_js_service() {
    let script = format!("{}/tests/js/requests_server.ts", env!("CARGO_MANIFEST_DIR"));
    let mut process =
        tokio::process::Command::new("bun").arg(script).stdout(Stdio::piped()).kill_on_drop(true).spawn().unwrap();
    let mut lines = BufReader::new(process.stdout.take().unwrap()).lines();
    let port = lines.next_line().await.unwrap().expect("the JS server prints its port");
    let requester = requester(&port, "test-secret").await;

    let at = DateTime::from_millis(1_785_844_800_123);
    let greeting = requester.request("app", &JsGreet { name: "Ada".to_string(), at }).await.unwrap();
    assert_eq!(greeting, Greeting { message: "Hello Ada from JS".to_string(), at, is_date: true });

    let nothing: Option<Value> = requester.call("app", "jsNothing", json!({})).await.unwrap();
    assert_eq!(nothing, None);

    let fail = |kind: &'static str| requester.call::<Value>("app", "jsFail", json!({"kind": kind}));
    let error = fail("user").await.unwrap_err();
    assert!(matches!(
        &error,
        Error::User { code, message, extra: Some(extra) }
            if code == "notFound" && message == "User was not found" && *extra == json!({"id": 1})
    ));
    let error = fail("validation").await.unwrap_err();
    let Error::Validation { errors, labels } = &error else { panic!("expected a validation error, got {error:?}") };
    assert_eq!(*errors, vec![("userId".to_string(), "required".to_string())]);
    assert_eq!(*labels, vec![("userId".to_string(), "User".to_string())]);
    assert_eq!(
        internal_message(fail("permissions").await.unwrap_err()),
        "Echoes request network error calling app/jsFail: Client is not allowed to perform this action [users.read]"
    );
    assert_eq!(internal_message(fail("crash").await.unwrap_err()), "Echoes request network error calling app/jsFail: JS crashed");

    let error = self::requester(&port, "wrong").await.call::<Value>("app", "jsNothing", json!({})).await.unwrap_err();
    assert_eq!(internal_message(error), "Echoes request network error calling app/jsNothing: Echoes invalid signature");

    process.kill().await.unwrap();
}
