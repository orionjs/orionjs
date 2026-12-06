//! What answers the requests the Rust routes don't: the Orionjs app, or a 404. With
//! [`crate::App::express_compat`], also the Express behaviors clients may rely on.

use axum::Router;
use axum::body::Body;
use axum::extract::Request;
use axum::http::{HeaderValue, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use orionrs_core::node::NodeClient;
use tower::ServiceExt as _;

/// The request's URI before its trailing slash was toggled, to forward it as it came.
#[derive(Clone)]
struct OriginalUri(Uri);

/// Sets the fallbacks of `routes`. Without Node or Express compatibility they keep axum's
/// defaults (404, and 405 for a path without the method).
pub(crate) fn with_fallback(routes: Router, node: Option<NodeClient>, express: bool) -> Router {
    if node.is_none() && !express {
        return routes;
    }
    let last = move |request: Request| last_fallback(node.clone(), request);
    if !express {
        // Also when a Rust route has the path but not the method, so `POST /items` still
        // reaches Node after `GET /items` moves to Rust.
        return routes.method_not_allowed_fallback(last.clone()).fallback(last);
    }
    let retry = routes.clone().method_not_allowed_fallback(last.clone()).fallback(last.clone());
    let first = move |request: Request| {
        let (retry, last) = (retry.clone(), last.clone());
        async move {
            match toggle_trailing_slash(request.uri()) {
                Some(toggled) => {
                    let mut request = request;
                    let original = std::mem::replace(request.uri_mut(), toggled);
                    request.extensions_mut().insert(OriginalUri(original));
                    match retry.oneshot(request).await {
                        Ok(response) => response,
                        Err(infallible) => match infallible {},
                    }
                }
                None => last(request).await,
            }
        }
    };
    routes.method_not_allowed_fallback(first.clone()).fallback(first)
}

async fn last_fallback(node: Option<NodeClient>, mut request: Request) -> Response {
    if let Some(OriginalUri(uri)) = request.extensions_mut().remove::<OriginalUri>() {
        *request.uri_mut() = uri;
    }
    match node {
        Some(node) => node.forward(request).await,
        None => not_found(&request),
    }
}

/// Express matches routes with or without one trailing slash: `/items/` is `/items`, and
/// `/items` is a route declared as `/items/`.
fn toggle_trailing_slash(uri: &Uri) -> Option<Uri> {
    let path = uri.path();
    let toggled = match path.strip_suffix('/') {
        Some(trimmed) if trimmed.is_empty() || trimmed.ends_with('/') => return None,
        Some(trimmed) => trimmed.to_string(),
        None => format!("{path}/"),
    };
    let path_and_query = match uri.query() {
        Some(query) => format!("{toggled}?{query}"),
        None => toggled,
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
    use axum::routing::get;
    use tower::ServiceExt as _;

    use super::{toggle_trailing_slash, with_fallback};

    async fn call(router: &Router, method: &str, uri: &str) -> (StatusCode, String) {
        let request = Request::builder().method(method).uri(uri).body(Body::empty()).unwrap();
        let response = router.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        (status, String::from_utf8(body.to_vec()).unwrap())
    }

    #[test]
    fn toggles_one_trailing_slash() {
        let toggle = |uri: &str| toggle_trailing_slash(&uri.parse().unwrap()).map(|uri| uri.to_string());
        assert_eq!(toggle("/items/?a=1").as_deref(), Some("/items?a=1"));
        assert_eq!(toggle("/items/"), Some("/items".into()));
        assert_eq!(toggle("/items"), Some("/items/".into()));
        assert_eq!(toggle("/"), None);
        assert_eq!(toggle("/items//"), None);
    }

    #[tokio::test]
    async fn keeps_axum_defaults_without_express_compat() {
        let router = with_fallback(Router::new().route("/items", get(|| async { "items" })), None, false);
        assert_eq!(call(&router, "GET", "/items/").await.0, StatusCode::NOT_FOUND);
        assert_eq!(call(&router, "POST", "/items").await.0, StatusCode::METHOD_NOT_ALLOWED);
    }

    #[tokio::test]
    async fn answers_like_express() {
        let item = Router::new()
            .route("/items/{id}", get(|path: axum::extract::Path<String>| async move { path.0 }))
            .route("/list/", get(|| async { "list" }));
        let router = with_fallback(item, None, true);
        assert_eq!(call(&router, "GET", "/items/a/").await, (StatusCode::OK, "a".into()));
        assert_eq!(call(&router, "GET", "/list").await, (StatusCode::OK, "list".into()));
        let (status, page) = call(&router, "POST", "/items/a/").await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert!(page.contains("<pre>Cannot POST /items/a/</pre>"));
        let (status, page) = call(&router, "GET", "/a'b").await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert!(page.contains("<pre>Cannot GET /a&#39;b</pre>"));
    }
}
