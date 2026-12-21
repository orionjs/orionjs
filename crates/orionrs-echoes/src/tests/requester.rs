//! The request client against the Rust receiver, served on a local port.

use std::net::SocketAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use orionrs_core::Error;
use orionrs_pulse::bson::DateTime;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{EchoRequest, Echoes, OrUndefined, Requester};

#[derive(Serialize, Deserialize)]
struct Greet {
    name: String,
    at: DateTime,
}

#[derive(Serialize, Deserialize, Debug, PartialEq)]
struct Greeting {
    message: String,
    at: DateTime,
}

impl EchoRequest for Greet {
    const METHOD: &'static str = "greet";
    type Response = Greeting;
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct FindUser {
    user_id: Option<String>,
}

impl EchoRequest for FindUser {
    const METHOD: &'static str = "findUser";
    type Response = Value;
}

#[derive(Serialize, Deserialize)]
struct Slow {}

impl EchoRequest for Slow {
    const METHOD: &'static str = "slow";
    type Response = bool;
}

#[derive(Serialize, Deserialize)]
struct MaybeName {
    name: Option<String>,
}

impl EchoRequest for MaybeName {
    const METHOD: &'static str = "maybeName";
    type Response = OrUndefined<String>;
}

fn receiver() -> Echoes {
    Echoes::new()
        .password("test-secret")
        .json_request(|params: Greet| async move { Ok(Greeting { message: format!("Hello {}", params.name), at: params.at }) })
        .json_request(|params: FindUser| async move {
            match params.user_id.as_deref() {
                Some("missing") => Err(Error::user_with_extra("notFound", "User was not found", json!({"id": 1}))),
                Some("forbidden") => Err(Error::permissions("users.read")),
                Some("crash") => Err(Error::internal("database is down")),
                Some(_) => Ok(json!({"ok": true})),
                None => Err(Error::validation_with_labels(
                    [("userId", "required"), ("name", "notString")],
                    [("userId", "User"), ("name", "Name")],
                )),
            }
        })
        .json_request(|_: Slow| async move {
            tokio::time::sleep(Duration::from_secs(2)).await;
            Ok(true)
        })
        .json_request(|params: MaybeName| async move { Ok(params.name.into()) })
}

#[derive(Default)]
struct Server {
    attempts: AtomicUsize,
    captured: Mutex<Vec<(Value, Option<String>)>>,
}

/// The receiver at `/echoes-services`, plus `/flaky` (503 on its first call), `/redirect`
/// (307 to the receiver), `/created` (a 201), `/undefined` (an answer with `undefined`s) and
/// `/capture` (records the body and answers `undefined`).
async fn serve() -> (SocketAddr, Arc<Server>) {
    let server = Arc::new(Server::default());
    let (echoes, _) = receiver().start().await.unwrap();
    let flaky = server.clone();
    let captured = server.clone();
    let router = echoes
        .route(
            "/flaky",
            post(move |axum::Json(request): axum::Json<Value>| async move {
                if flaky.attempts.fetch_add(1, Ordering::SeqCst) == 0 {
                    if request["body"]["method"] == "truncated" {
                        return "{".into_response();
                    }
                    return (StatusCode::SERVICE_UNAVAILABLE, "not ready").into_response();
                }
                axum::Json(json!({"result": "\"ok\""})).into_response()
            }),
        )
        .route(
            "/redirect",
            post(|| async { Response::builder().status(307).header("location", "/echoes-services").body(axum::body::Body::empty()).unwrap() }),
        )
        .route("/created", post(|| async { (StatusCode::CREATED, axum::Json(json!({"result": "1"}))) }))
        .route("/undefined", post(|| async { axum::Json(json!({"result": r#"{"a":undefined,"b":[1,undefined],"c":{"d":undefined}}"#})) }))
        .route(
            "/capture",
            post(move |headers: HeaderMap, axum::Json(body): axum::Json<Value>| async move {
                let agent = headers.get("user-agent").map(|agent| agent.to_str().unwrap().to_string());
                captured.captured.lock().unwrap().push((body, agent));
                axum::Json(json!({"result": "undefined"}))
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    (address, server)
}

async fn requester(address: SocketAddr, password: &str) -> Requester {
    let echoes = Echoes::new()
        .password(password)
        .service("users", format!("http://{address}/echoes-services"))
        .service("flaky", format!("http://{address}/flaky"));
    let requester = echoes.requester();
    let _handle = echoes.start().await.unwrap();
    requester
}

fn internal_message(error: Error) -> String {
    match error {
        Error::Internal(message) => message,
        error => panic!("expected an internal error, got {error:?}"),
    }
}

#[tokio::test]
async fn calls_a_request_echo() {
    let (address, _) = serve().await;
    let requester = requester(address, "test-secret").await;
    let at = DateTime::from_millis(1_785_844_800_123);
    let greeting = requester.request_json("users", &Greet { name: "Ada <b>".to_string(), at }).await.unwrap();
    assert_eq!(greeting, Greeting { message: "Hello Ada <b>".to_string(), at });

    let found: Value = requester.call_json("users", "findUser", json!({"userId": "1"})).await.unwrap();
    assert_eq!(found, json!({"ok": true}));

    // A URL instead of a service name, like `getServiceURL`.
    let url = format!("http://{address}/echoes-services");
    let name: Option<String> = requester.call_json(&url, "maybeName", json!({"name": "Ada"})).await.unwrap();
    assert_eq!(name.as_deref(), Some("Ada"));
    let name: Option<String> = requester.call_json(&url, "maybeName", json!({})).await.unwrap();
    assert_eq!(name, None);
}

#[tokio::test]
async fn sends_the_js_body() {
    let (address, server) = serve().await;
    let requester = requester(address, "test-secret").await;
    let before = DateTime::now().timestamp_millis();
    let url = format!("http://{address}/capture");
    let answer: Option<String> = requester.call_json(&url, "greet", json!({"name": "Ada"})).await.unwrap();
    assert_eq!(answer, None);

    let (body, agent) = server.captured.lock().unwrap()[0].clone();
    assert_eq!(agent.as_deref(), Some("Orionjs-Echoes/1.1"));
    let keys: Vec<&String> = body["body"].as_object().unwrap().keys().collect();
    assert_eq!(keys, ["method", "service", "serializedParams", "date"]);
    assert_eq!(body["body"]["method"], "greet");
    assert_eq!(body["body"]["service"], url);
    assert_eq!(body["body"]["serializedParams"], r#"{"name":"Ada"}"#);
    let date = crate::js::parse_iso_string(body["body"]["date"].as_str().unwrap()).unwrap();
    assert!(date >= before);
    assert_eq!(body["signature"], "4b28dcf94896a8825bf4b7c14d2e056a2ab14d20");
}

#[tokio::test]
async fn rethrows_user_and_validation_errors() {
    let (address, _) = serve().await;
    let requester = requester(address, "test-secret").await;
    let find = |user_id: Option<&str>| FindUser { user_id: user_id.map(str::to_string) };

    let error = requester.request_json("users", &find(Some("missing"))).await.unwrap_err();
    assert!(matches!(
        &error,
        Error::User { code, message, extra: Some(extra) }
            if code == "notFound" && message == "User was not found" && *extra == json!({"id": 1})
    ));

    let error = requester.request_json("users", &find(None)).await.unwrap_err();
    let Error::Validation { errors, labels } = &error else { panic!("expected a validation error, got {error:?}") };
    let pairs = |entries: &[(&str, &str)]| entries.iter().map(|(a, b)| ((*a).to_string(), (*b).to_string())).collect::<Vec<_>>();
    let codes: Vec<(String, String)> = errors.iter().map(|(key, code)| (key.clone(), code.to_string())).collect();
    assert_eq!(codes, pairs(&[("userId", "required"), ("name", "notString")]));
    assert_eq!(*labels, pairs(&[("userId", "User"), ("name", "Name")]));
    // Propagated with `?`, it answers this service's caller like the remote one did.
    assert_eq!(
        crate::requests::error_response(&error),
        json!({
            "error": "Validation Error: {userId: required, name: notString}",
            "errorInfo": {
                "error": "validationError",
                "message": "Validation Error",
                "validationErrors": {"userId": "required", "name": "notString"},
                "labels": {"userId": "User", "name": "Name"},
            },
            "isValidationError": true,
            "isUserError": false,
        })
    );
}

/// Like JS, only user and validation errors keep their kind.
#[tokio::test]
async fn makes_other_errors_internal() {
    let (address, _) = serve().await;
    let requester = requester(address, "test-secret").await;
    let find = |user_id: &str| FindUser { user_id: Some(user_id.to_string()) };

    let error = requester.request_json("users", &find("forbidden")).await.unwrap_err();
    assert_eq!(
        internal_message(error),
        "Echoes request error calling users/findUser: Client is not allowed to perform this action [users.read]"
    );
    let error = requester.request_json("users", &find("crash")).await.unwrap_err();
    assert_eq!(internal_message(error), "Echoes request error calling users/findUser: database is down");

    let wrong_key = self::requester(address, "wrong").await;
    let error = wrong_key.request_json("users", &find("1")).await.unwrap_err();
    assert_eq!(internal_message(error), "Echoes request error calling users/findUser: Echoes invalid signature");

    let error = requester.call_json::<Value>("billing", "getInvoice", json!({})).await.unwrap_err();
    assert_eq!(
        internal_message(error),
        "Echoes request network error calling billing/getInvoice: No URL found in echoes config for service billing"
    );

    let created = format!("http://{address}/created");
    let error = requester.call_json::<Value>(&created, "greet", json!({})).await.unwrap_err();
    assert!(internal_message(error).ends_with(": Wrong status code 201"));

    let error = requester.call_json::<u32>("users", "maybeName", json!({"name": "Ada"})).await.unwrap_err();
    assert!(internal_message(error).starts_with("Invalid answer of users/maybeName: "));

    let error = Echoes::new().password("test-secret").requester().call_json::<Value>("users", "greet", json!({})).await.unwrap_err();
    assert_eq!(
        internal_message(error),
        "Echoes request network error calling users/greet: No URL found in echoes config for service users"
    );
}

#[tokio::test]
async fn calls_before_echoes_start_with_what_was_set_after_taking_the_requester() {
    let (address, _) = serve().await;
    let echoes = Echoes::new();
    let requester = echoes.requester();
    let echoes = echoes.password("test-secret").service("users", format!("http://{address}/echoes-services"));

    let found: Value = requester.call_json("users", "findUser", json!({"userId": "1"})).await.unwrap();
    assert_eq!(found, json!({"ok": true}));

    let echoes = echoes.password("wrong");
    let error = requester.call_json::<Value>("users", "findUser", json!({"userId": "1"})).await.unwrap_err();
    assert_eq!(internal_message(error), "Echoes request error calling users/findUser: Echoes invalid signature");
    drop(echoes);
}

#[tokio::test]
async fn times_out() {
    let (address, _) = serve().await;
    let requester = requester(address, "test-secret").await.timeout(Duration::from_millis(100));
    let started = Instant::now();
    let error = requester.request_json("users", &Slow {}).await.unwrap_err();
    assert_eq!(internal_message(error), "Echoes request network error calling users/slow: Echoes request timed out after 100ms");
    assert!(started.elapsed() < Duration::from_secs(1));
}

#[tokio::test]
async fn refuses_to_call_without_a_password() {
    let (address, server) = serve().await;
    let requester = requester(address, "").await;
    let url = format!("http://{address}/capture");
    let error = requester.call_json::<Value>(&url, "greet", json!({})).await.unwrap_err();
    assert!(internal_message(error).starts_with("The echoes password is missing"));
    assert!(server.captured.lock().unwrap().is_empty());
}

#[derive(Serialize)]
struct SlowUsers {}

crate::echo_api! {
    UsersClient("users") {
        #[echo(timeout_ms = 100, retries = 0)]
        fn slow(SlowUsers) -> bool = "slow", json;
    }
}

#[derive(Serialize)]
struct FlakyPing {}

crate::echo_api! {
    FlakyClient("flaky") {
        #[echo(retries = 1)]
        fn ping(FlakyPing) -> String = "ping", json;
    }
}

/// Generated clients use the contract's service and defaults. An explicit requester setting
/// takes precedence even when retries are set to zero.
#[tokio::test]
async fn sends_with_the_options_of_the_request() {
    let (address, server) = serve().await;
    let requester = requester(address, "test-secret").await;
    let timed_out = |millis: u32| format!("Echoes request network error calling users/slow: Echoes request timed out after {millis}ms");
    assert_eq!(SlowUsers::RETRIES, Some(0));
    let error = UsersClient::new(requester.clone()).with_json().slow(SlowUsers {}).await.unwrap_err();
    assert_eq!(internal_message(error), timed_out(100));
    let error = requester.request_json("users", &SlowUsers {}).await.unwrap_err();
    assert_eq!(internal_message(error), timed_out(100));
    let users = UsersClient::new(requester.clone().timeout(Duration::from_millis(50))).with_protobuf();
    let error = users.slow(SlowUsers {}).await.unwrap_err();
    assert_eq!(internal_message(error), timed_out(50));

    assert_eq!(FlakyPing::TIMEOUT, None);
    assert_eq!(FlakyClient::new(requester.clone()).with_json().ping(FlakyPing {}).await.unwrap(), "ok");
    assert_eq!(server.attempts.load(Ordering::SeqCst), 2);
    server.attempts.store(0, Ordering::SeqCst);
    let flaky = FlakyClient::new(requester.clone().retries(0)).with_protobuf();
    let error = flaky.ping(FlakyPing {}).await.unwrap_err();
    assert!(internal_message(error).ends_with("Request failed with status code 503"));
    assert_eq!(server.attempts.load(Ordering::SeqCst), 1);

    let at = DateTime::from_millis(0);
    let error = requester.send_json(&Greet { name: "Ada".to_string(), at }).await.unwrap_err();
    assert_eq!(internal_message(error), "Echo request greet has no service (EchoRequest::SERVICE)");
}

#[tokio::test]
async fn retries_failed_calls() {
    let (address, server) = serve().await;
    let error = requester(address, "test-secret").await.call_json::<String>("flaky", "ping", json!({})).await.unwrap_err();
    assert_eq!(internal_message(error), "Echoes request network error calling flaky/ping: Request failed with status code 503");

    server.attempts.store(0, Ordering::SeqCst);
    let started = Instant::now();
    let answer: String = requester(address, "test-secret").await.retries(1).call_json("flaky", "ping", json!({})).await.unwrap();
    assert_eq!(answer, "ok");
    assert_eq!(server.attempts.load(Ordering::SeqCst), 2);
    assert!(started.elapsed() >= Duration::from_millis(200));

    // A truncated JSON envelope is retried even when the transport returned 200.
    server.attempts.store(0, Ordering::SeqCst);
    let answer: String = requester(address, "test-secret").await.retries(1).call_json("flaky", "truncated", json!({})).await.unwrap();
    assert_eq!(answer, "ok");
    assert_eq!(server.attempts.load(Ordering::SeqCst), 2);

    // Connection errors are retried too.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let closed = format!("http://{}/echoes-services", listener.local_addr().unwrap());
    drop(listener);
    let started = Instant::now();
    let error = requester(address, "test-secret").await.retries(2).call_json::<Value>(&closed, "ping", json!({})).await.unwrap_err();
    assert!(internal_message(error).starts_with(&format!("Echoes request network error calling {closed}/ping: client error (Connect)")));
    assert!(started.elapsed() >= Duration::from_millis(400));
}

#[tokio::test]
async fn decodes_undefined_like_params() {
    let (address, _) = serve().await;
    let requester = requester(address, "test-secret").await;
    let answer: Value = requester.call_json(&format!("http://{address}/undefined"), "any", json!({})).await.unwrap();
    assert_eq!(answer, json!({"a": null, "b": [1, null], "c": {"d": null}}));

    // `call_bson`: the answer as parsed, with its `undefined` properties (items are `null`).
    let answer = requester.call_bson(&format!("http://{address}/undefined"), "any", json!({})).await.unwrap();
    let undefined = orionrs_pulse::bson::Bson::Undefined;
    assert_eq!(answer, orionrs_pulse::bson::bson!({"a": undefined.clone(), "b": [1, null], "c": {"d": undefined}}));
}

/// A generic caller whose response type isn't `'static`-bounded still compiles, as in 5.1.13
/// (justo-service's `request_with`).
#[allow(dead_code)]
async fn request_with<P>(requester: &Requester, service: &str, params: &P) -> Result<P::Response, Error>
where
    P: EchoRequest + Serialize,
    P::Response: serde::de::DeserializeOwned,
{
    requester.request_json(service, params).await
}

#[tokio::test]
async fn follows_redirects() {
    let (address, _) = serve().await;
    let requester = requester(address, "test-secret").await;
    let url = format!("http://{address}/redirect");
    let name: Option<String> = requester.call_json(&url, "maybeName", json!({"name": "Ada"})).await.unwrap();
    assert_eq!(name.as_deref(), Some("Ada"));
}

#[test]
fn resolves_redirect_locations() {
    let base: axum::http::Uri = "http://users:3000/api/echoes-services".parse().unwrap();
    let resolve = |location: &str| crate::requester::redirect_uri(&base, location).unwrap().to_string();
    assert_eq!(resolve("https://other/echoes"), "https://other/echoes");
    assert_eq!(resolve("//other:80/echoes"), "http://other:80/echoes");
    assert_eq!(resolve("/echoes"), "http://users:3000/echoes");
    assert_eq!(resolve("v2"), "http://users:3000/api/v2");
}
