use std::sync::Arc;

use orionrs_core::Error;
use orionrs_pulse::bson::DateTime;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{StubNode, call, call_raw};
use crate::node::NodeHost;
use crate::{EchoRequest, Echoes};

/// `createHmac('sha1', 'test-secret').update('').digest('hex')`.
const SIGNATURE: &str = "4b28dcf94896a8825bf4b7c14d2e056a2ab14d20";

#[derive(Deserialize)]
struct GreetParams {
    name: String,
    at: DateTime,
    tags: Option<Vec<Option<String>>>,
}

#[derive(Serialize)]
struct Greeting {
    message: String,
    at: DateTime,
    tags: usize,
}

impl EchoRequest for GreetParams {
    const METHOD: &'static str = "greet";
    type Response = Greeting;
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FindUser {
    user_id: Option<String>,
}

impl EchoRequest for FindUser {
    const METHOD: &'static str = "findUser";
    type Response = Value;
}

#[derive(Deserialize)]
struct Crash {}

impl EchoRequest for Crash {
    const METHOD: &'static str = "crash";
    type Response = ();
}

#[derive(Deserialize)]
struct MaybeName {
    name: Option<String>,
}

impl EchoRequest for MaybeName {
    const METHOD: &'static str = "maybeName";
    type Response = crate::OrUndefined<String>;
}

fn echoes() -> Echoes {
    Echoes::new()
        .password("test-secret")
        .request(|params: GreetParams| async move {
            Ok(Greeting {
                message: format!("Hello {}", params.name),
                at: params.at,
                tags: params.tags.map_or(0, |tags| tags.len()),
            })
        })
        .request(|params: FindUser| async move {
            match params.user_id.as_deref() {
                Some("missing") => {
                    Err(Error::user_with_extra("notFound", "User was not found", json!({"id": 1})))
                }
                Some(_) => Ok(json!({"ok": true})),
                None => Err(Error::validation([("userId", "required"), ("name", "notString")])),
            }
        })
        .request(|_: Crash| async move { Err(Error::internal("database is down")) })
        .request(|params: MaybeName| async move { Ok(params.name.into()) })
}

async fn router(node: Option<Arc<StubNode>>) -> axum::Router {
    let node = node.map(|node| node as Arc<dyn NodeHost>);
    echoes().start_with(node).await.unwrap().0
}

fn request(method: &str, serialized_params: &str, signature: &str) -> Value {
    json!({
        "body": {
            "method": method,
            "service": "users",
            "serializedParams": serialized_params,
            "date": "2026-01-01T00:00:00.000Z",
        },
        "signature": signature,
    })
}

#[test]
fn signs_like_js() {
    assert_eq!(crate::requests::get_signature("test-secret"), SIGNATURE);
    assert_eq!(crate::requests::get_signature(""), "fbdb1d1b18aa6c08324b7d64b71fb76370690e1d");
}

#[tokio::test]
async fn runs_a_rust_request_echo() {
    let params = r#"{"name":"Ada \u003Cb\u003E","at":new Date("2026-08-04T12:00:00.123Z"),"tags":["a",undefined],"extra":undefined}"#;
    let (status, body) = call(router(None).await, request("greet", params, SIGNATURE)).await;
    assert_eq!(status, 200);
    assert_eq!(
        body,
        json!({"result": r#"{"message":"Hello Ada \u003Cb\u003E","at":new Date("2026-08-04T12:00:00.123Z"),"tags":2}"#})
    );
}

#[tokio::test]
async fn rejects_a_wrong_signature() {
    let (status, body) = call(router(None).await, request("greet", "{}", "nope")).await;
    assert_eq!(status, 200);
    assert_eq!(
        body,
        json!({"error": "Echoes invalid signature", "errorInfo": null, "isValidationError": false, "isUserError": false})
    );
}

#[tokio::test]
async fn answers_undefined() {
    let router = router(None).await;
    let (_, body) = call(router.clone(), request("maybeName", r#"{"name":"Ada"}"#, SIGNATURE)).await;
    assert_eq!(body, json!({"result": r#""Ada""#}));
    let (_, body) = call(router, request("maybeName", "{}", SIGNATURE)).await;
    assert_eq!(body, json!({"result": "undefined"}));
}

#[tokio::test]
async fn answers_json_like_express() {
    use tower::ServiceExt;
    let body = serde_json::to_vec(&request("greet", r#"{"name":"Ada"}"#, SIGNATURE)).unwrap();
    let request = axum::http::Request::post("/echoes-services")
        .header("content-type", "application/json")
        .body(axum::body::Body::from(body))
        .unwrap();
    let response = router(None).await.oneshot(request).await.unwrap();
    assert_eq!(response.headers()["content-type"], "application/json; charset=utf-8");
}

#[tokio::test]
async fn runs_its_own_layers() {
    use axum::response::IntoResponse as _;
    use tower::ServiceExt as _;
    let guard = axum::middleware::from_fn(|request: axum::extract::Request, next: axum::middleware::Next| async move {
        if request.headers().contains_key("x-forwarded-for") {
            return axum::http::StatusCode::FORBIDDEN.into_response();
        }
        next.run(request).await
    });
    let (router, _handle) = echoes().layer(guard).start_with(None).await.unwrap();
    let body = serde_json::to_vec(&request("greet", r#"{"name":"Ada"}"#, SIGNATURE)).unwrap();
    let call = |forwarded: bool| {
        let mut request = axum::http::Request::post("/echoes-services").header("content-type", "application/json");
        if forwarded {
            request = request.header("x-forwarded-for", "1.2.3.4");
        }
        router.clone().oneshot(request.body(axum::body::Body::from(body.clone())).unwrap())
    };
    assert_eq!(call(true).await.unwrap().status(), 403);
    assert_eq!(call(false).await.unwrap().status(), 200);
}

/// The JS receiver checks the signature before reading the rest of the body.
#[tokio::test]
async fn checks_the_signature_before_the_body() {
    let router = router(None).await;
    let (status, body) = call(router.clone(), json!({"nothing": true})).await;
    assert_eq!((status, body["error"].as_str()), (200, Some("Echoes invalid signature")));
    let (status, body) = call(router.clone(), json!({"signature": SIGNATURE})).await;
    assert_eq!((status, body["error"].as_str()), (200, Some("Echo named undefined not found in this service")));
    let mut object_params = request("maybeName", "{}", SIGNATURE);
    object_params["body"]["serializedParams"] = json!({"name": "Ada"});
    let (_, body) = call(router, object_params).await;
    assert_eq!(body["error"], "Error deserializing echo message");
}

#[tokio::test]
async fn answers_user_and_validation_errors_like_js() {
    let router = router(None).await;
    let (_, body) = call(router.clone(), request("findUser", r#"{"userId":"missing"}"#, SIGNATURE)).await;
    assert_eq!(
        body,
        json!({
            "error": "User was not found",
            "errorInfo": {"error": "notFound", "message": "User was not found", "extra": {"id": 1}},
            "isValidationError": false,
            "isUserError": true,
        })
    );

    let (_, body) = call(router.clone(), request("findUser", "undefined", SIGNATURE)).await;
    assert_eq!(
        body,
        json!({
            "error": "Validation Error: {userId: required, name: notString}",
            "errorInfo": {
                "error": "validationError",
                "message": "Validation Error",
                "validationErrors": {"userId": "required", "name": "notString"},
                "labels": {},
            },
            "isValidationError": true,
            "isUserError": false,
        })
    );

    let (_, body) = call(router.clone(), request("crash", "{}", SIGNATURE)).await;
    assert_eq!(
        body,
        json!({"error": "database is down", "errorInfo": null, "isValidationError": false, "isUserError": false})
    );

    let (_, body) = call(router, request("greet", "{\"name\":", SIGNATURE)).await;
    assert_eq!(body["error"], "Error deserializing echo message");
}

#[tokio::test]
async fn forwards_other_methods_to_node() {
    let node = StubNode::new();
    let router = router(Some(node.clone())).await;
    let original = request("jsMethod", "{}", "whatever node checks");
    let (status, body) = call(router.clone(), original.clone()).await;
    assert_eq!((status, body), (200, json!({"result": "\"from node\""})));

    let (_, body) = call_raw(router, b"not json".to_vec()).await;
    assert_eq!(body, json!({"result": "\"from node\""}));

    let forwarded = node.forwarded.lock().unwrap().clone();
    assert_eq!(forwarded.len(), 2);
    assert_eq!(forwarded[0].0, "/echoes-services");
    assert_eq!(serde_json::from_slice::<Value>(&forwarded[0].1).unwrap(), original);
    assert_eq!(forwarded[1].1, b"not json");
}

#[tokio::test]
async fn answers_unknown_methods_without_node() {
    let router = router(None).await;
    let (_, body) = call(router.clone(), request("jsMethod", "{}", SIGNATURE)).await;
    assert_eq!(body["error"], "Echo named jsMethod not found in this service");
    let (status, _) = call_raw(router, b"not json".to_vec()).await;
    assert_eq!(status, 400);
}
