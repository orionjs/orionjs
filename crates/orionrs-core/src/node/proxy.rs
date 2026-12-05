//! Forwards the public requests the Rust routes don't handle to Orionjs.

use std::net::SocketAddr;

use axum::body::Body;
use axum::extract::{ConnectInfo, Request};
use axum::http::header::{self, HeaderMap, HeaderName, HeaderValue};
use axum::http::{StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use hyper_util::client::legacy::Client;
use hyperlocal::UnixConnector;
use serde_json::json;

use super::process::NodeSocket;

const X_FORWARDED_FOR: HeaderName = HeaderName::from_static("x-forwarded-for");
const X_FORWARDED_PROTO: HeaderName = HeaderName::from_static("x-forwarded-proto");
const X_FORWARDED_HOST: HeaderName = HeaderName::from_static("x-forwarded-host");
/// Proves a request to the app comes from the host. Never forwarded from public requests.
pub(crate) const HOST_TOKEN: HeaderName = HeaderName::from_static("x-orion-host-token");

/// Forwards a public request to Node through its socket.
pub(crate) async fn forward(
    http: &Client<UnixConnector, Body>,
    socket: &NodeSocket,
    mut request: Request,
) -> Response {
    let path = request.uri().path_and_query().map_or("/", |path| path.as_str());
    *request.uri_mut() = Uri::from(hyperlocal::Uri::new(socket.path(), path));
    // First, so a `Connection` header can't remove what the host sets.
    remove_hop_by_hop_headers(request.headers_mut());
    set_forwarded_headers(&mut request);

    match http.request(request).await {
        Ok(response) => {
            let mut response = response.map(Body::new);
            remove_hop_by_hop_headers(response.headers_mut());
            response
        }
        Err(error) if error.is_connect() => {
            socket.mark_unavailable();
            unavailable("Orionjs is restarting")
        }
        Err(error) => {
            tracing::error!(%error, "Error forwarding the request to Orionjs");
            unavailable("Error forwarding the request to Orionjs")
        }
    }
}

pub(crate) fn unavailable(message: &str) -> Response {
    let body = json!({"error": "OrionjsUnavailable", "message": message});
    (StatusCode::BAD_GATEWAY, axum::Json(body)).into_response()
}

fn set_forwarded_headers(request: &mut Request) {
    let client_ip = request
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|ConnectInfo(address)| address.ip().to_string());
    let headers = request.headers_mut();
    if let Some(client_ip) = client_ip {
        let mut chain: Vec<&str> = headers
            .get_all(&X_FORWARDED_FOR)
            .iter()
            .filter_map(|value| value.to_str().ok())
            .collect();
        chain.push(&client_ip);
        let value = chain.join(", ");
        if let Ok(value) = HeaderValue::from_str(&value) {
            headers.insert(X_FORWARDED_FOR, value);
        }
    }
    // The host only serves plain HTTP; a client can't claim otherwise.
    headers.insert(X_FORWARDED_PROTO, HeaderValue::from_static("http"));
    headers.remove(HOST_TOKEN);
    // Express trusts it for `req.hostname`; the Host header is the real one.
    headers.remove(X_FORWARDED_HOST);
}

/// Connection-level headers belong to each hop, not to the forwarded message.
fn remove_hop_by_hop_headers(headers: &mut HeaderMap) {
    let listed: Vec<HeaderName> = headers
        .get_all(header::CONNECTION)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .filter_map(|name| HeaderName::try_from(name.trim()).ok())
        // The request needs these whatever the client lists.
        .filter(|name| *name != header::HOST && *name != header::CONTENT_LENGTH)
        .collect();
    for name in listed {
        headers.remove(name);
    }
    for name in [
        header::CONNECTION,
        header::PROXY_AUTHENTICATE,
        header::PROXY_AUTHORIZATION,
        header::TE,
        header::TRAILER,
        header::TRANSFER_ENCODING,
        header::UPGRADE,
    ] {
        headers.remove(name);
    }
    headers.remove("keep-alive");
}
