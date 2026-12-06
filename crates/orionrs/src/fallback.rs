//! What answers the requests the Rust routes don't: the app's fallback, the Orionjs app, or a
//! 404. With [`crate::App::express_compat`], also the Express behaviors clients may rely on.

use axum::Router;
use axum::body::Body;
use axum::extract::{MatchedPath, Request};
use axum::http::{HeaderValue, StatusCode, Uri, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::MethodRouter;
use orionrs_core::node::NodeClient;
use tower::ServiceExt as _;

/// What answers after the Rust routes.
pub(crate) struct Fallbacks {
    pub node: Option<NodeClient>,
    /// [`crate::App::fallback`].
    pub handler: Option<MethodRouter>,
    pub express: bool,
}

/// The URI the request came with, to answer or forward it as it came after trying other paths.
#[derive(Clone)]
struct OriginalUri(Uri);

/// The route a probe matched: its template (`/items/{id}`).
#[derive(Clone)]
struct ProbeMatch(String);

/// Another path Express would match the request with.
struct Candidate {
    path: String,
    /// The path with the request's case, when `path` is in lowercase: path params keep it.
    cased_path: Option<String>,
}

/// Sets the fallbacks of `routes`. Without any of them they keep axum's defaults (404, and 405
/// for a path without the method).
pub(crate) fn with_fallback(routes: Router, fallbacks: Fallbacks) -> Router {
    let Fallbacks { node, handler, express } = fallbacks;
    if node.is_none() && handler.is_none() && !express {
        return routes;
    }
    let last = move |request: Request| last_fallback(node.clone(), handler.clone(), express, request);
    if !express {
        // Also when a Rust route has the path but not the method, so `POST /items` still
        // reaches Node after `GET /items` moves to Rust.
        return routes.method_not_allowed_fallback(last.clone()).fallback(last);
    }
    let exact = routes.clone().method_not_allowed_fallback(last.clone()).fallback(last.clone());
    // Finds the route a path matches without running it.
    let probe = routes.clone().route_layer(middleware::from_fn(|request: Request, _next: Next| async move {
        let template = request.extensions().get::<MatchedPath>().map(|path| path.as_str().to_string());
        let mut response = StatusCode::OK.into_response();
        if let Some(template) = template {
            response.extensions_mut().insert(ProbeMatch(template));
        }
        response
    }));
    let first = move |request: Request| retry(probe.clone(), exact.clone(), last.clone(), request);
    routes.method_not_allowed_fallback(first.clone()).fallback(first)
}

/// Runs the route of the first other path Express would match, or answers like no route did.
async fn retry<F, Fut>(probe: Router, exact: Router, last: F, mut request: Request) -> Response
where
    F: FnOnce(Request) -> Fut,
    Fut: Future<Output = Response>,
{
    for candidate in get_candidates(request.uri().path()) {
        let Some(uri) = with_path(request.uri(), &candidate.path) else { continue };
        let Ok(probe_request) = Request::builder().method(request.method().clone()).uri(uri).body(Body::empty()) else {
            continue;
        };
        let Ok(response) = probe.clone().oneshot(probe_request).await;
        let Some(ProbeMatch(template)) = response.extensions().get::<ProbeMatch>().cloned() else { continue };
        let path = match &candidate.cased_path {
            Some(cased_path) => merge_case(&template, cased_path),
            None => candidate.path,
        };
        let Some(uri) = with_path(request.uri(), &path) else { continue };
        let original = std::mem::replace(request.uri_mut(), uri);
        request.extensions_mut().insert(OriginalUri(original));
        let Ok(response) = exact.oneshot(request).await;
        return response;
    }
    last(request).await
}

/// The route's literal segments with the request's other segments (its params).
fn merge_case(template: &str, cased_path: &str) -> String {
    let cased: Vec<&str> = cased_path.split('/').collect();
    let mut segments = Vec::new();
    for (index, segment) in template.split('/').enumerate() {
        if segment.starts_with("{*") {
            segments.extend(cased.get(index..).unwrap_or_default());
            break;
        }
        match (segment.contains('{'), cased.get(index)) {
            (true, Some(cased)) => segments.push(*cased),
            _ => segments.push(segment),
        }
    }
    segments.join("/")
}

/// Express matches routes with or without one trailing slash (`/items/` is `/items`, and
/// `/items` is a route declared as `/items/`), and without regard to case (`/Items`).
fn get_candidates(path: &str) -> Vec<Candidate> {
    let lowercase = path.to_ascii_lowercase();
    let toggled = toggle_trailing_slash(path);
    let mut candidates = Vec::new();
    if let Some(toggled) = &toggled {
        candidates.push(Candidate { path: toggled.clone(), cased_path: None });
    }
    if lowercase != path {
        candidates.push(Candidate { path: lowercase.clone(), cased_path: Some(path.to_string()) });
        if let (Some(toggled), Some(lowercase_toggled)) = (toggled, toggle_trailing_slash(&lowercase)) {
            candidates.push(Candidate { path: lowercase_toggled, cased_path: Some(toggled) });
        }
    }
    candidates
}

async fn last_fallback(node: Option<NodeClient>, handler: Option<MethodRouter>, express: bool, mut request: Request) -> Response {
    if let Some(OriginalUri(uri)) = request.extensions_mut().remove::<OriginalUri>() {
        *request.uri_mut() = uri;
    }
    if let Some(handler) = handler {
        let Ok(response) = handler.oneshot(request).await;
        return response;
    }
    match node {
        Some(node) => node.forward(request).await,
        None if express => not_found(&request),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

/// The path with one trailing slash added or removed. `None` for `/` and paths ending in `//`.
fn toggle_trailing_slash(path: &str) -> Option<String> {
    match path.strip_suffix('/') {
        Some(trimmed) if trimmed.is_empty() || trimmed.ends_with('/') => None,
        Some(trimmed) => Some(trimmed.to_string()),
        None => Some(format!("{path}/")),
    }
}

/// `uri` with another path and the same query.
fn with_path(uri: &Uri, path: &str) -> Option<Uri> {
    let path_and_query = match uri.query() {
        Some(query) => format!("{path}?{query}"),
        None => path.to_string(),
    };
    let mut parts = uri.clone().into_parts();
    parts.path_and_query = Some(path_and_query.parse().ok()?);
    Uri::from_parts(parts).ok()
}

/// Express' 404 page (`finalhandler`): `Cannot GET /path`.
fn not_found(request: &Request) -> Response {
    let message = format!("Cannot {} {}", request.method(), escape_html(request.uri().path()));
    let page = format!(
        "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n<title>Error</title>\n</head>\n<body>\n<pre>{message}</pre>\n</body>\n</html>\n"
    );
    let headers = [
        (header::CONTENT_SECURITY_POLICY, HeaderValue::from_static("default-src 'none'")),
        (header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff")),
        (header::CONTENT_TYPE, HeaderValue::from_static("text/html; charset=utf-8")),
    ];
    (StatusCode::NOT_FOUND, headers, Body::from(page)).into_response()
}

fn escape_html(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&#39;")
}

#[cfg(test)]
mod tests {
    use axum::Router;
    use axum::body::{Body, to_bytes};
    use axum::http::{Request, StatusCode};
    use axum::routing::{any, get};
    use tower::ServiceExt as _;

    use super::{Fallbacks, merge_case, toggle_trailing_slash, with_fallback};

    async fn call(router: &Router, method: &str, uri: &str) -> (StatusCode, String) {
        let request = Request::builder().method(method).uri(uri).body(Body::empty()).unwrap();
        let response = router.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        (status, String::from_utf8(body.to_vec()).unwrap())
    }

    fn express(routes: Router) -> Router {
        with_fallback(routes, Fallbacks { node: None, handler: None, express: true })
    }

    #[test]
    fn toggles_one_trailing_slash() {
        assert_eq!(toggle_trailing_slash("/items/").as_deref(), Some("/items"));
        assert_eq!(toggle_trailing_slash("/items").as_deref(), Some("/items/"));
        assert_eq!(toggle_trailing_slash("/"), None);
        assert_eq!(toggle_trailing_slash("/items//"), None);
    }

    #[test]
    fn keeps_the_case_of_params() {
        assert_eq!(merge_case("/items/{id}", "/Items/AbC"), "/items/AbC");
        assert_eq!(merge_case("/files/{*rest}", "/FILES/A/b"), "/files/A/b");
        assert_eq!(merge_case("/health-check", "/Health-Check"), "/health-check");
    }

    #[tokio::test]
    async fn keeps_axum_defaults_without_express_compat() {
        let items = Router::new().route("/items", get(|| async { "items" }));
        let router = with_fallback(items, Fallbacks { node: None, handler: None, express: false });
        assert_eq!(call(&router, "GET", "/items/").await.0, StatusCode::NOT_FOUND);
        assert_eq!(call(&router, "POST", "/items").await.0, StatusCode::METHOD_NOT_ALLOWED);
    }

    #[tokio::test]
    async fn answers_like_express() {
        let item = Router::new()
            .route("/items/{id}", get(|path: axum::extract::Path<String>| async move { path.0 }))
            .route("/list/", get(|| async { "list" }));
        let router = express(item);
        assert_eq!(call(&router, "GET", "/items/a/").await, (StatusCode::OK, "a".into()));
        assert_eq!(call(&router, "GET", "/list").await, (StatusCode::OK, "list".into()));
        assert_eq!(call(&router, "GET", "/Items/AbC").await, (StatusCode::OK, "AbC".into()));
        assert_eq!(call(&router, "GET", "/ITEMS/AbC/?x=1").await, (StatusCode::OK, "AbC".into()));
        assert_eq!(call(&router, "GET", "/LIST").await, (StatusCode::OK, "list".into()));
        let (status, page) = call(&router, "POST", "/Items/a/").await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert!(page.contains("<pre>Cannot POST /Items/a/</pre>"));
        let (status, page) = call(&router, "GET", "/a'b").await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert!(page.contains("<pre>Cannot GET /a&#39;b</pre>"));
    }

    #[tokio::test]
    async fn runs_the_app_fallback_after_trying_the_routes() {
        let health = Router::new().route("/health-check", get(|| async { "ok" }));
        let handler = any(|uri: axum::http::Uri| async move { format!("link {}", uri.path()) });
        let router = with_fallback(health, Fallbacks { node: None, handler: Some(handler), express: true });
        assert_eq!(call(&router, "GET", "/Health-Check/").await, (StatusCode::OK, "ok".into()));
        assert_eq!(call(&router, "GET", "/AbC").await, (StatusCode::OK, "link /AbC".into()));
    }
}
