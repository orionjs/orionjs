//! What answers the requests the Rust routes don't: the app's fallback, the Orionjs app, or a
//! 404. Paths match the routes exactly, with their case and trailing slash.

use axum::Router;
use axum::extract::Request;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::MethodRouter;
use orionrs_core::node::NodeClient;
use tower::ServiceExt as _;

/// What answers after the Rust routes.
pub(crate) struct Fallbacks {
    pub node: Option<NodeClient>,
    /// [`crate::App::fallback`].
    pub handler: Option<MethodRouter>,
}

/// Sets the fallbacks of `routes`. Without any of them they keep axum's defaults (404, and 405
/// for a path without the method).
pub(crate) fn with_fallback(routes: Router, fallbacks: Fallbacks) -> Router {
    let Fallbacks { node, handler } = fallbacks;
    if node.is_none() && handler.is_none() {
        return routes;
    }
    let last = move |request: Request| last_fallback(node.clone(), handler.clone(), request);
    // Also when a Rust route has the path but not the method, so `POST /items` still reaches
    // Node after `GET /items` moves to Rust.
    routes.method_not_allowed_fallback(last.clone()).fallback(last)
}

async fn last_fallback(node: Option<NodeClient>, handler: Option<MethodRouter>, request: Request) -> Response {
    if let Some(handler) = handler {
        let Ok(response) = handler.oneshot(request).await;
        return response;
    }
    match node {
        Some(node) => node.forward(request).await,
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

#[cfg(test)]
mod tests {
    use axum::Router;
    use axum::body::{Body, to_bytes};
    use axum::http::{Request, StatusCode};
    use axum::routing::{any, get};
    use tower::ServiceExt as _;

    use super::{Fallbacks, with_fallback};

    async fn call(router: &Router, method: &str, uri: &str) -> (StatusCode, String) {
        let request = Request::builder().method(method).uri(uri).body(Body::empty()).unwrap();
        let response = router.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        (status, String::from_utf8(body.to_vec()).unwrap())
    }

    #[tokio::test]
    async fn keeps_axum_defaults_without_fallbacks() {
        let items = Router::new().route("/items", get(|| async { "items" }));
        let router = with_fallback(items, Fallbacks { node: None, handler: None });
        assert_eq!(call(&router, "GET", "/items/").await.0, StatusCode::NOT_FOUND);
        assert_eq!(call(&router, "POST", "/items").await.0, StatusCode::METHOD_NOT_ALLOWED);
    }

    #[tokio::test]
    async fn runs_the_app_fallback_for_other_paths_and_methods() {
        let health = Router::new().route("/health-check", get(|| async { "ok" }));
        let handler = any(|request: axum::extract::Request| async move {
            format!("link {} {}", request.method(), request.uri().path())
        });
        let router = with_fallback(health, Fallbacks { node: None, handler: Some(handler) });
        assert_eq!(call(&router, "GET", "/health-check").await, (StatusCode::OK, "ok".into()));
        assert_eq!(call(&router, "GET", "/AbC").await, (StatusCode::OK, "link GET /AbC".into()));
        assert_eq!(call(&router, "GET", "/health-check/").await, (StatusCode::OK, "link GET /health-check/".into()));
        assert_eq!(call(&router, "POST", "/health-check").await, (StatusCode::OK, "link POST /health-check".into()));
    }
}
