//! axum's `Json`, `Path` and `Query`, but a request they can't read is answered with an
//! Orionjs `UserError` (400 `{error, message, extra: {reason}}`) instead of axum's plain-text
//! rejection. The reason can quote what the client sent, so it goes in `extra`, which isn't
//! logged. Rejections axum counts as server errors (a route that doesn't match its extractor)
//! are internal errors.

use axum::extract::rejection::{JsonRejection, PathRejection, QueryRejection};
use axum::extract::{FromRequest, FromRequestParts, OptionalFromRequest, OptionalFromRequestParts, Request};
use axum::http::StatusCode;
use axum::http::request::Parts;
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use serde_json::json;

use crate::Error;

fn rejection_error(code: &str, message: &str, status: StatusCode, reason: String) -> Error {
    if status.is_server_error() {
        return Error::internal(reason);
    }
    Error::user_with_extra(code, message, json!({"reason": reason}))
}

fn json_error(rejection: &JsonRejection) -> Error {
    rejection_error("invalidJson", "Invalid JSON body", rejection.status(), rejection.body_text())
}

fn path_error(rejection: &PathRejection) -> Error {
    rejection_error("invalidPath", "Invalid path", rejection.status(), rejection.body_text())
}

fn query_error(rejection: &QueryRejection) -> Error {
    rejection_error("invalidQuery", "Invalid query string", rejection.status(), rejection.body_text())
}

/// [`axum::Json`]: reads a JSON body and answers with JSON. An unreadable body is a
/// `UserError` with code `invalidJson`.
#[derive(Debug, Clone, Copy, Default)]
pub struct Json<T>(pub T);

impl<T, S> FromRequest<S> for Json<T>
where
    axum::Json<T>: FromRequest<S, Rejection = JsonRejection>,
    S: Send + Sync,
{
    type Rejection = Error;

    async fn from_request(request: Request, state: &S) -> Result<Self, Error> {
        let axum::Json(value) = axum::Json::<T>::from_request(request, state).await.map_err(|r| json_error(&r))?;
        Ok(Self(value))
    }
}

/// `Option<Json<T>>`: `None` without a `Content-Type`.
impl<T, S> OptionalFromRequest<S> for Json<T>
where
    axum::Json<T>: OptionalFromRequest<S, Rejection = JsonRejection>,
    S: Send + Sync,
{
    type Rejection = Error;

    async fn from_request(request: Request, state: &S) -> Result<Option<Self>, Error> {
        let value = <axum::Json<T> as OptionalFromRequest<S>>::from_request(request, state)
            .await
            .map_err(|r| json_error(&r))?;
        Ok(value.map(|axum::Json(value)| Self(value)))
    }
}

impl<T: Serialize> IntoResponse for Json<T> {
    fn into_response(self) -> Response {
        axum::Json(self.0).into_response()
    }
}

/// [`axum::extract::Path`]. Path params that don't match `T` are a `UserError` with code
/// `invalidPath`.
#[derive(Debug, Clone, Copy, Default)]
pub struct Path<T>(pub T);

impl<T, S> FromRequestParts<S> for Path<T>
where
    axum::extract::Path<T>: FromRequestParts<S, Rejection = PathRejection>,
    S: Send + Sync,
{
    type Rejection = Error;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Error> {
        let axum::extract::Path(value) =
            axum::extract::Path::<T>::from_request_parts(parts, state).await.map_err(|r| path_error(&r))?;
        Ok(Self(value))
    }
}

/// `Option<Path<T>>`, with [axum's semantics](axum::extract::Path#optionpatht-behavior).
impl<T, S> OptionalFromRequestParts<S> for Path<T>
where
    axum::extract::Path<T>: OptionalFromRequestParts<S, Rejection = PathRejection>,
    S: Send + Sync,
{
    type Rejection = Error;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Option<Self>, Error> {
        let value = <axum::extract::Path<T> as OptionalFromRequestParts<S>>::from_request_parts(parts, state)
            .await
            .map_err(|r| path_error(&r))?;
        Ok(value.map(|axum::extract::Path(value)| Self(value)))
    }
}

/// [`axum::extract::Query`]. A query string that doesn't match `T` is a `UserError` with code
/// `invalidQuery`.
#[derive(Debug, Clone, Copy, Default)]
pub struct Query<T>(pub T);

impl<T, S> FromRequestParts<S> for Query<T>
where
    axum::extract::Query<T>: FromRequestParts<S, Rejection = QueryRejection>,
    S: Send + Sync,
{
    type Rejection = Error;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Error> {
        let axum::extract::Query(value) =
            axum::extract::Query::<T>::from_request_parts(parts, state).await.map_err(|r| query_error(&r))?;
        Ok(Self(value))
    }
}

#[cfg(test)]
mod tests {
    use axum::Router;
    use axum::body::Body;
    use axum::http::{StatusCode, header};
    use axum::routing::post;
    use http_body_util::BodyExt;
    use serde::Deserialize;
    use serde_json::{Value, json};
    use tower::ServiceExt;

    use super::{Json, Path, Query};

    #[derive(Deserialize)]
    struct Input {
        name: String,
    }

    async fn answer(status: StatusCode, request: axum::http::Request<Body>) -> Value {
        let app = Router::new()
            .route("/{id}", post(|Path(id): Path<u32>, Json(input): Json<Input>| async move {
                Json(json!({"id": id, "name": input.name}))
            }));
        let response = app.oneshot(request).await.unwrap();
        assert_eq!(response.status(), status);
        let body = response.into_body().collect().await.unwrap().to_bytes();
        serde_json::from_slice(&body).unwrap()
    }

    fn request(path: &str, body: &str) -> axum::http::Request<Body> {
        axum::http::Request::post(path)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_owned()))
            .unwrap()
    }

    #[tokio::test]
    async fn reads_valid_requests() {
        let body = answer(StatusCode::OK, request("/1", r#"{"name": "a"}"#)).await;
        assert_eq!(body, json!({"id": 1, "name": "a"}));
    }

    #[tokio::test]
    async fn answers_unreadable_requests_with_user_errors() {
        let body = answer(StatusCode::BAD_REQUEST, request("/1", r#"{"name": 1}"#)).await;
        assert_eq!(body["error"], "invalidJson");
        assert_eq!(body["message"], "Invalid JSON body");
        assert!(body["extra"]["reason"].as_str().unwrap().contains("expected a string"));

        let body = answer(StatusCode::BAD_REQUEST, request("/x", r#"{"name": "a"}"#)).await;
        assert_eq!(body["error"], "invalidPath");
    }

    #[tokio::test]
    async fn answers_routes_that_dont_match_their_extractors_with_internal_errors() {
        let app = Router::new().route("/{a}/{b}", post(|Path(id): Path<u32>| async move { id.to_string() }));
        let response = app.oneshot(request("/1/2", "{}")).await.unwrap();
        assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
    }

    #[tokio::test]
    async fn reads_optional_bodies() {
        let app = Router::new().route("/", post(|input: Option<Json<Input>>| async move {
            input.map_or_else(|| "none".to_owned(), |Json(input)| input.name)
        }));
        let empty = axum::http::Request::post("/").body(Body::empty()).unwrap();
        let response = app.oneshot(empty).await.unwrap();
        let body = response.into_body().collect().await.unwrap().to_bytes();
        assert_eq!(body, "none");
    }

    #[tokio::test]
    async fn reads_query_strings() {
        #[derive(Deserialize)]
        struct Page {
            page: u32,
        }
        let app = Router::new().route("/", axum::routing::get(|Query(query): Query<Page>| async move {
            query.page.to_string()
        }));
        let response = app.clone().oneshot(axum::http::Request::get("/?page=2").body(Body::empty()).unwrap());
        assert_eq!(response.await.unwrap().status(), StatusCode::OK);

        let response = app.oneshot(axum::http::Request::get("/?page=x").body(Body::empty()).unwrap()).await.unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        let body = response.into_body().collect().await.unwrap().to_bytes();
        assert_eq!(serde_json::from_slice::<Value>(&body).unwrap()["error"], "invalidQuery");
    }
}
