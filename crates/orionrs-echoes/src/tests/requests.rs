use orionrs_core::Error;
use orionrs_pulse::bson::DateTime;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{call, call_raw};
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
        .json_request(|params: GreetParams| async move {
            Ok(Greeting {
                message: format!("Hello {}", params.name),
                at: params.at,
                tags: params.tags.map_or(0, |tags| tags.len()),
            })
        })
        .json_request(|params: FindUser| async move {
            match params.user_id.as_deref() {
                Some("missing") => {
                    Err(Error::user_with_extra("notFound", "User was not found", json!({"id": 1})))
                }
                Some(_) => Ok(json!({"ok": true})),
                None => Err(Error::validation([("userId", "required"), ("name", "notString")])),
            }
        })
        .json_request(|_: Crash| async move { Err(Error::internal("database is down")) })
        .json_request(|params: MaybeName| async move { Ok(params.name.into()) })
}

async fn router() -> axum::Router {
    echoes().start().await.unwrap().0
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
    let (status, body) = call(router().await, request("greet", params, SIGNATURE)).await;
    assert_eq!(status, 200);
    assert_eq!(
        body,
        json!({"result": r#"{"message":"Hello Ada \u003Cb\u003E","at":new Date("2026-08-04T12:00:00.123Z"),"tags":2}"#})
    );
}

#[tokio::test]
async fn rejects_a_wrong_signature() {
    let (status, body) = call(router().await, request("greet", "{}", "nope")).await;
    assert_eq!(status, 200);
    assert_eq!(
        body,
        json!({"error": "Echoes invalid signature", "errorInfo": null, "isValidationError": false, "isUserError": false})
    );
}

#[tokio::test]
async fn answers_undefined() {
    let router = router().await;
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
    let response = router().await.oneshot(request).await.unwrap();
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
    let (router, _handle) = echoes().layer(guard).start().await.unwrap();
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
    let router = router().await;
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
    let router = router().await;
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
async fn answers_unknown_methods() {
    let router = router().await;
    let (_, body) = call(router.clone(), request("jsMethod", "{}", SIGNATURE)).await;
    assert_eq!(body["error"], "Echo named jsMethod not found in this service");
    let (status, _) = call_raw(router, b"not json".to_vec()).await;
    assert_eq!(status, 400);
}

/// An empty password signs with a public constant, so request echoes don't start without one,
/// and a service without them doesn't answer echoes requests at all.
#[tokio::test]
async fn needs_a_password_for_request_echoes() {
    let error = echoes().password("").start().await.unwrap_err();
    assert!(error.message().starts_with("The echoes password is missing"), "{error:?}");

    let (router, _handle) = Echoes::new().password("").start().await.unwrap();
    let (status, _) = call(router, request("greet", "{}", &crate::requests::get_signature(""))).await;
    assert_eq!(status, 404);
}

#[tokio::test]
async fn answers_413_only_over_the_limit() {
    use tower::ServiceExt;
    let send = |body: axum::body::Body| async {
        let request = axum::http::Request::post("/echoes-services").body(body).unwrap();
        router().await.oneshot(request).await.unwrap().status().as_u16()
    };
    let failing = futures_util::stream::iter([
        Ok(axum::body::Bytes::from_static(b"{\"signature\":")),
        Err(std::io::Error::other("connection reset")),
    ]);
    assert_eq!(send(axum::body::Body::from_stream(failing)).await, 400);
    assert_eq!(send(axum::body::Body::from(vec![b' '; 10 * 1024 * 1024 + 1])).await, 413);
}
