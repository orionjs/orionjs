//! Forwards the public requests the Rust routes don't handle to Orionjs, including protocol
//! upgrades (the WebSocket of GraphQL subscriptions), which are tunneled both ways.

use std::net::SocketAddr;

use axum::body::Body;
use axum::extract::{ConnectInfo, Request};
use axum::http::header::{self, HeaderMap, HeaderName, HeaderValue};
use axum::http::{StatusCode, Uri, Version};
use axum::response::{IntoResponse, Response};
use hyper::upgrade::OnUpgrade;
use hyper_util::client::legacy::Client;
use hyper_util::rt::TokioIo;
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
    let upgrade = take_upgrade(&mut request);
    // First, so a `Connection` header can't remove what the host sets.
    remove_hop_by_hop_headers(request.headers_mut());
    set_forwarded_headers(&mut request);
    if let Some((protocol, _)) = &upgrade {
        set_upgrade_headers(request.headers_mut(), protocol.clone());
    }

    match http.request(request).await {
        Ok(response) => match upgrade {
            Some((_, client)) if response.status() == StatusCode::SWITCHING_PROTOCOLS => {
                tunnel(response, client)
            }
            _ => {
                let mut response = response.map(Body::new);
                remove_hop_by_hop_headers(response.headers_mut());
                response
            }
        },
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

/// The protocol a request asks to switch to (`Upgrade: websocket` with `Connection: upgrade`)
/// and the client connection hyper hands over once the switch is answered.
fn take_upgrade(request: &mut Request) -> Option<(HeaderValue, OnUpgrade)> {
    if request.version() != Version::HTTP_11 {
        return None;
    }
    let asks_upgrade = request
        .headers()
        .get_all(header::CONNECTION)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .any(|token| token.trim().eq_ignore_ascii_case("upgrade"));
    let protocol = request.headers().get(header::UPGRADE)?.clone();
    if !asks_upgrade {
        return None;
    }
    let client = request.extensions_mut().remove::<OnUpgrade>()?;
    Some((protocol, client))
}

fn set_upgrade_headers(headers: &mut HeaderMap, protocol: HeaderValue) {
    headers.insert(header::CONNECTION, HeaderValue::from_static("upgrade"));
    headers.insert(header::UPGRADE, protocol);
}

/// Answers the client with Node's `101 Switching Protocols` and copies bytes between both
/// connections until either side closes.
fn tunnel(mut response: hyper::Response<hyper::body::Incoming>, client: OnUpgrade) -> Response {
    let node = hyper::upgrade::on(&mut response);
    let (mut parts, _) = response.into_parts();
    let protocol = parts.headers.get(header::UPGRADE).cloned();
    remove_hop_by_hop_headers(&mut parts.headers);
    if let Some(protocol) = protocol {
        set_upgrade_headers(&mut parts.headers, protocol);
    }
    tokio::spawn(async move {
        let (client, node) = match tokio::try_join!(client, node) {
            Ok(connections) => connections,
            Err(error) => {
                tracing::warn!(%error, "Error upgrading a connection forwarded to Orionjs");
                return;
            }
        };
        let (mut client, mut node) = (TokioIo::new(client), TokioIo::new(node));
        if let Err(error) = tokio::io::copy_bidirectional(&mut client, &mut node).await {
            tracing::debug!(%error, "An upgraded connection to Orionjs closed with an error");
        }
    });
    Response::from_parts(parts, Body::empty())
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

#[cfg(test)]
mod tests {
    use axum::Router;
    use hyper_util::client::legacy::Client;
    use hyper_util::rt::TokioExecutor;
    use hyperlocal::UnixConnector;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{TcpListener, TcpStream, UnixListener};

    use super::forward;
    use crate::node::process::NodeSocket;

    /// Reads until the end of the HTTP head and returns it.
    async fn read_head(stream: &mut (impl AsyncReadExt + Unpin)) -> String {
        let mut head = Vec::new();
        while !head.ends_with(b"\r\n\r\n") {
            let mut byte = [0; 1];
            assert_eq!(stream.read(&mut byte).await.unwrap(), 1, "connection closed");
            head.push(byte[0]);
        }
        String::from_utf8(head).unwrap().to_ascii_lowercase()
    }

    /// A Node app that switches every request to an echo protocol and sends its request head back.
    fn echo_node(path: std::path::PathBuf) {
        let listener = UnixListener::bind(path).unwrap();
        tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let head = read_head(&mut stream).await;
            let answer = "HTTP/1.1 101 Switching Protocols\r\nconnection: upgrade\r\nupgrade: echo\r\n\r\n";
            stream.write_all(answer.as_bytes()).await.unwrap();
            stream.write_all(head.as_bytes()).await.unwrap();
            let mut buffer = [0; 64];
            loop {
                let read = stream.read(&mut buffer).await.unwrap();
                if read == 0 {
                    break;
                }
                stream.write_all(&buffer[..read]).await.unwrap();
            }
        });
    }

    #[tokio::test]
    async fn tunnels_upgraded_connections_to_node() {
        let directory = tempfile_directory();
        let socket = NodeSocket::ready_at(directory.join("node.sock"));
        echo_node(socket.path().to_path_buf());
        let http = Client::builder(TokioExecutor::new()).build(UnixConnector);
        let app = Router::new().fallback(move |request| {
            let (http, socket) = (http.clone(), socket.clone());
            async move { forward(&http, &socket, request).await }
        });
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let mut client = TcpStream::connect(address).await.unwrap();
        let request = "GET /subscriptions HTTP/1.1\r\nhost: app\r\nconnection: keep-alive, Upgrade\r\nupgrade: echo\r\nsec-websocket-protocol: graphql-transport-ws\r\n\r\n";
        client.write_all(request.as_bytes()).await.unwrap();

        let answer = read_head(&mut client).await;
        assert!(answer.starts_with("http/1.1 101"), "{answer}");
        assert!(answer.contains("upgrade: echo"), "{answer}");
        let forwarded = read_head(&mut client).await;
        assert!(forwarded.starts_with("get /subscriptions http/1.1"), "{forwarded}");
        assert!(forwarded.contains("connection: upgrade\r\n"), "{forwarded}");
        assert!(forwarded.contains("upgrade: echo\r\n"), "{forwarded}");
        assert!(forwarded.contains("sec-websocket-protocol: graphql-transport-ws\r\n"), "{forwarded}");
        assert!(!forwarded.contains("keep-alive"), "{forwarded}");

        client.write_all(b"ping").await.unwrap();
        let mut pong = [0; 4];
        client.read_exact(&mut pong).await.unwrap();
        assert_eq!(&pong, b"ping");
        std::fs::remove_dir_all(directory).unwrap();
    }

    fn tempfile_directory() -> std::path::PathBuf {
        let directory = std::env::temp_dir().join(format!("orionrs-proxy-{:x}", rand::random::<u64>()));
        std::fs::create_dir_all(&directory).unwrap();
        directory
    }
}
