//! What answers the requests the Rust routes don't: the app's fallback, the Orionjs app, or a
//! 404. Paths match the routes exactly, with their case and trailing slash.

use axum::Router;
use axum::extract::Request;
use axum::http::StatusCode;
use axum::http::header::ALLOW;
use axum::response::{IntoResponse, Response};
use axum::routing::MethodRouter;
use orionrs_core::node::NodeClient;
use tower::ServiceExt as _;
use tower::util::MapResponse;

/// What answers after the Rust routes.
pub(crate) struct Fallbacks {
    pub node: Option<NodeClient>,
    /// [`crate::App::fallback`].
    pub handler: Option<MethodRouter>,
}

impl Fallbacks {
    pub(crate) fn is_empty(&self) -> bool {
        self.node.is_none() && self.handler.is_none()
    }
}

/// Sets the fallbacks of `routes`. Without any of them they keep axum's defaults (404, and 405
/// for a path without the method).
pub(crate) fn with_fallback(routes: Router, fallbacks: Fallbacks) -> Router {
    if fallbacks.is_empty() {
        return routes;
    }
    let Fallbacks { node, handler } = fallbacks;
    let last = move |request: Request| last_fallback(node.clone(), handler.clone(), request);
    // Also when a Rust route has the path but not the method, so `POST /items` still reaches
    // Node after `GET /items` moves to Rust.
    routes.method_not_allowed_fallback(last.clone()).fallback(last)
}

/// A response that had no `Allow` of its own when it left the routes.
#[derive(Clone, Copy)]
struct WithoutAllow;

/// Marks the responses without an `Allow` header, outside the app's layers. Axum adds the
/// methods of a Rust route to whatever answers its path with another method (Node, the app's
/// fallback or a layer, `Allow: GET,HEAD` on a `POST`), which Express doesn't, so
/// [`without_axum_allow`] takes them out again. Only for routes with fallbacks: without them,
/// axum's own `405` keeps its `Allow`.
pub(crate) fn mark_without_allow(router: Router) -> Router {
    router.layer(axum::middleware::map_response(|mut response: Response| async move {
        if !response.headers().contains_key(ALLOW) {
            response.extensions_mut().insert(WithoutAllow);
        }
        response
    }))
}

pub(crate) type Served = MapResponse<Router, fn(Response) -> Response>;

/// The router as served: without the `Allow` axum added to a marked response. It runs after
/// axum, which adds the header outside every `Router::layer`.
pub(crate) fn without_axum_allow(router: Router) -> Served {
    MapResponse::new(router, remove_axum_allow as fn(Response) -> Response)
}

fn remove_axum_allow(mut response: Response) -> Response {
    if response.extensions_mut().remove::<WithoutAllow>().is_some() {
        response.headers_mut().remove(ALLOW);
    }
    response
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

    use super::{Fallbacks, mark_without_allow, with_fallback, without_axum_allow};

    async fn call(router: &Router, method: &str, uri: &str) -> (StatusCode, String) {
        let request = Request::builder().method(method).uri(uri).body(Body::empty()).unwrap();
        let response = router.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        (status, String::from_utf8(body.to_vec()).unwrap())
    }

    /// The `Allow` header served for `method` on `uri`, through the routes with `handler`.
    async fn allow(handler: Option<axum::routing::MethodRouter>, method: &str, uri: &str) -> Option<String> {
        let items = Router::new().route("/items", get(|| async { "items" }));
        let fallbacks = Fallbacks { node: None, handler };
        let marks = !fallbacks.is_empty();
        let mut router = with_fallback(items, fallbacks);
        if marks {
            router = mark_without_allow(router);
        }
        let request = Request::builder().method(method).uri(uri).body(Body::empty()).unwrap();
        let response = without_axum_allow(router).oneshot(request).await.unwrap();
        response.headers().get("allow").map(|allow| allow.to_str().unwrap().to_owned())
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

    #[tokio::test]
    async fn answers_other_methods_without_the_allow_of_the_rust_route() {
        let plain = || Some(any(|| async { "app" }));
        assert_eq!(allow(plain(), "POST", "/items").await, None);
        assert_eq!(allow(plain(), "GET", "/items").await, None);
        let own = Some(any(|| async { ([("allow", "PUT")], "app") }));
        assert_eq!(allow(own, "POST", "/items").await.as_deref(), Some("PUT"));
        assert_eq!(allow(None, "POST", "/items").await.as_deref(), Some("GET,HEAD"));
    }
}
