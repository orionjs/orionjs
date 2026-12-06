//! Calls into the Orionjs app through its socket: public requests the host forwards, and the
//! host actions that run the jobs and echoes still written in JavaScript.

use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::extract::Request;
use axum::http::header::{self, HeaderValue};
use axum::http::{Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use http_body_util::BodyExt;
use hyper_util::client::legacy::Client;
use hyper_util::rt::TokioExecutor;
use hyperlocal::UnixConnector;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tokio::sync::watch;

use super::process::NodeSocket;
use super::proxy;

const READY_TIMEOUT: Duration = Duration::from_secs(30);
const RETRY_DELAY: Duration = Duration::from_millis(500);

/// What the app registered for the host, by service (`jobs`, `echoes`).
#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    /// Changes when Node restarts.
    pub instance_id: String,
    pub version: u64,
    #[serde(default)]
    pub services: serde_json::Map<String, Value>,
}

impl Manifest {
    /// `None` if the app didn't register the service.
    pub fn service<T: DeserializeOwned>(&self, name: &str) -> Result<Option<T>, serde_json::Error> {
        self.services.get(name).cloned().map(serde_json::from_value).transpose()
    }
}

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum NodeError {
    /// The action didn't reach the app: Node isn't running, or hasn't registered the service
    /// yet (it is starting). Safe to retry; nothing ran.
    #[error("Orionjs is not available")]
    Unavailable,
    /// The connection broke after the action was sent, so it may have run.
    #[error("The connection to Orionjs broke while running {action}")]
    Interrupted { action: String },
    #[error("Orionjs failed to run {action}: {message}")]
    Action { action: String, message: String },
    #[error("Unexpected answer from Orionjs: {0}")]
    Decode(#[from] serde_json::Error),
}

#[derive(Clone)]
pub struct NodeClient {
    http: Client<UnixConnector, Body>,
    socket: NodeSocket,
    manifest: watch::Sender<Option<Arc<Manifest>>>,
    token: HeaderValue,
}

impl std::fmt::Debug for NodeClient {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("NodeClient").finish_non_exhaustive()
    }
}

impl NodeClient {
    #[expect(clippy::expect_used, reason = "the host token is always random hex, a valid header value")]
    pub(crate) fn new(socket: NodeSocket, token: &str) -> Self {
        let http = Client::builder(TokioExecutor::new()).build(UnixConnector);
        let token = HeaderValue::from_str(token).expect("A hex token");
        Self { http, socket, manifest: watch::channel(None).0, token }
    }

    /// Runs a host action (`jobs.execute`, `echoes.deliver`...) and decodes its JSON answer.
    /// Waits up to 30 seconds for Node to be running.
    pub async fn call<R: DeserializeOwned>(
        &self,
        action: &str,
        body: &impl Serialize,
    ) -> Result<R, NodeError> {
        if !self.socket.wait_ready(READY_TIMEOUT).await {
            return Err(NodeError::Unavailable);
        }
        let uri = hyperlocal::Uri::new(self.socket.path(), &format!("/__orion/host/{action}"));
        let mut request = Request::new(Body::from(serde_json::to_vec(body)?));
        *request.method_mut() = Method::POST;
        *request.uri_mut() = Uri::from(uri);
        let headers = request.headers_mut();
        headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("application/json"));
        headers.insert(proxy::HOST_TOKEN, self.token.clone());

        let interrupted = || NodeError::Interrupted { action: action.to_string() };
        let response = self.http.request(request).await.map_err(|error| {
            if !error.is_connect() {
                return interrupted();
            }
            self.socket.mark_unavailable();
            NodeError::Unavailable
        })?;
        let status = response.status();
        let bytes = response.into_body().collect().await.map_err(|_| interrupted())?.to_bytes();
        if status == StatusCode::SERVICE_UNAVAILABLE {
            return Err(NodeError::Unavailable);
        }
        if status != StatusCode::OK {
            let message = serde_json::from_slice::<Value>(&bytes)
                .ok()
                .and_then(|body| body.get("message")?.as_str().map(String::from))
                .unwrap_or_else(|| status.to_string());
            return Err(NodeError::Action { action: action.to_string(), message });
        }
        Ok(serde_json::from_slice(&bytes)?)
    }

    /// Sends a public request to the app. Answers 502 if Node is not running.
    pub async fn forward(&self, request: Request) -> Response {
        // Express matches paths case-insensitively.
        if request.uri().path().to_ascii_lowercase().starts_with("/__orion/") {
            return StatusCode::NOT_FOUND.into_response();
        }
        if !self.socket.wait_ready(READY_TIMEOUT).await {
            return proxy::unavailable("Orionjs is not running");
        }
        proxy::forward(&self.http, &self.socket, request).await
    }

    /// The latest manifest, updated as soon as the app registers something or restarts.
    pub fn manifest(&self) -> watch::Receiver<Option<Arc<Manifest>>> {
        self.manifest.subscribe()
    }

    /// Long-polls the manifest for as long as the host runs.
    pub(crate) async fn watch_manifest(self) {
        loop {
            let known = match self.manifest.borrow().as_deref() {
                Some(manifest) => {
                    json!({"instanceId": manifest.instance_id, "version": manifest.version})
                }
                None => json!({}),
            };
            match self.call::<Manifest>("manifest", &known).await {
                Ok(manifest) => {
                    let changed = self.manifest.borrow().as_deref().is_none_or(|current| {
                        current.instance_id != manifest.instance_id
                            || current.version != manifest.version
                    });
                    if changed {
                        tracing::debug!(version = manifest.version, "Orionjs manifest changed");
                        self.manifest.send_replace(Some(Arc::new(manifest)));
                    }
                }
                // Node restarting (orion dev), possibly in the middle of the long-poll.
                Err(NodeError::Unavailable | NodeError::Interrupted { .. }) => {
                    tokio::time::sleep(RETRY_DELAY).await;
                }
                Err(error) => {
                    tracing::warn!(%error, "Unable to read the Orionjs manifest");
                    tokio::time::sleep(RETRY_DELAY).await;
                }
            }
        }
    }
}
