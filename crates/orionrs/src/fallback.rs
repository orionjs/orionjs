//! What answers the requests the routes don't: the app's fallback ([`crate::App::fallback`]).
//! Paths match the routes exactly, with their case and trailing slash.

use axum::Router;
use axum::extract::Request;
use axum::response::Response;
use axum::routing::MethodRouter;
use tower::ServiceExt as _;

/// Sets `handler` as the fallback of `routes`. Without it they keep axum's defaults (404, and 405
/// for a path without the method).
pub(crate) fn with_fallback(routes: Router, handler: Option<MethodRouter>) -> Router {
    let Some(handler) = handler else {
        return routes;
    };
    let fallback = move |request: Request| run(handler.clone(), request);
    // Also when a route has the path but not the method, like a catch-all path in Express.
    routes.method_not_allowed_fallback(fallback.clone()).fallback(fallback)
}

async fn run(handler: MethodRouter, request: Request) -> Response {
    let Ok(response) = handler.oneshot(request).await;
    response
}

#[cfg(test)]
mod tests {
    use axum::Router;
    use axum::body::{Body, to_bytes};
    use axum::http::{Request, StatusCode};
    use axum::routing::{any, get};
    use tower::ServiceExt as _;

    use super::with_fallback;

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
        let router = with_fallback(items, None);
        assert_eq!(call(&router, "GET", "/items/").await.0, StatusCode::NOT_FOUND);
        assert_eq!(call(&router, "POST", "/items").await.0, StatusCode::METHOD_NOT_ALLOWED);
    }

    #[tokio::test]
    async fn runs_the_app_fallback_for_other_paths_and_methods() {
        let health = Router::new().route("/health-check", get(|| async { "ok" }));
        let handler = any(|request: axum::extract::Request| async move {
            format!("link {} {}", request.method(), request.uri().path())
        });
        let router = with_fallback(health, Some(handler));
        assert_eq!(call(&router, "GET", "/health-check").await, (StatusCode::OK, "ok".into()));
        assert_eq!(call(&router, "GET", "/AbC").await, (StatusCode::OK, "link GET /AbC".into()));
        assert_eq!(call(&router, "GET", "/health-check/").await, (StatusCode::OK, "link GET /health-check/".into()));
        assert_eq!(call(&router, "POST", "/health-check").await, (StatusCode::OK, "link POST /health-check".into()));
    }
}
