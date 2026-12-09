//! Orionjs echoes in Rust.
//!
//! Like routes, echoes move to Rust one at a time: the echoes defined here run in Rust and
//! every other one keeps running in the Orionjs app.
//!
//! - **Events** are consumed through Pulse ([`orionrs_pulse`]). The host also consumes the
//!   app's event echoes (from its `echoes` manifest) and runs them in Node with
//!   `echoes.deliver`, so retries and dead letters behave exactly as in JS. A Rust echo with
//!   the same topic wins.
//! - **Requests** (`POST /echoes-services`) run here when the method is a Rust echo and are
//!   forwarded to the app otherwise. Same signature, wire format and answers as JS.
//! - **Calls to other services** go through a [`Requester`] (`request()` in JS), with the
//!   same password and the URLs of [`Echoes::service`].
//!
//! ```no_run
//! # async fn run(db: orionrs_pulse::mongodb::Database, node: Option<orionrs_core::node::NodeClient>) -> orionrs_core::Result<()> {
//! use orionrs_echoes::{EchoEvent, EchoRequest, EventContext, Echoes};
//! use orionrs_pulse::ConnectOptions;
//! use serde::{Deserialize, Serialize};
//!
//! #[derive(Serialize, Deserialize)]
//! struct UserCreated { user_id: String }
//!
//! impl EchoEvent for UserCreated {
//!     const TOPIC: &'static str = "user.created";
//! }
//!
//! #[derive(Deserialize)]
//! struct GetUser { user_id: String }
//!
//! #[derive(Serialize)]
//! struct User { name: String }
//!
//! impl EchoRequest for GetUser {
//!     const METHOD: &'static str = "getUser";
//!     type Response = User;
//! }
//!
//! let echoes = Echoes::new()
//!     .pulse(ConnectOptions::new(db, "users"))
//!     .event(|params: UserCreated, context: EventContext| async move {
//!         tracing::info!(params.user_id, context.attempt, "user created");
//!         Ok(())
//!     })
//!     .request(|params: GetUser| async move {
//!         Ok(User { name: format!("User {}", params.user_id) })
//!     });
//! let publisher = echoes.publisher();
//! let (router, handle) = echoes.start(node).await?;
//! publisher.publish(&UserCreated { user_id: "1".into() }).await?;
//! // serve `router` ... then:
//! handle.stop().await;
//! # Ok(()) }
//! ```

mod dns;
mod echo;
mod events;
pub mod js;
mod node;
mod publisher;
mod requester;
mod requests;

use std::collections::{BTreeMap, HashSet};
use std::future::Future;
use std::sync::Arc;

use orionrs_core::{Error, ResultExt};
use orionrs_core::node::NodeClient;
use orionrs_pulse::{ConnectOptions, Pulse, SubscribeOptions};
use serde::Serialize;
use serde::de::DeserializeOwned;
use tokio::task::JoinHandle;

pub use echo::{BatchItem, EchoEvent, EchoRequest, EventContext, EventOptions, OrUndefined};
pub use orionrs_pulse;
pub use publisher::Publisher;
pub use requester::Requester;

use echo::{EventEcho, EventHandler, RequestFn};
use node::NodeHost;

const DEFAULT_HANDLER_PATH: &str = "/echoes-services";

/// The echoes of the host: build it, then [`Echoes::start`] it.
pub struct Echoes {
    pulse: Option<ConnectOptions>,
    defaults: SubscribeOptions,
    events: BTreeMap<String, EventEcho>,
    requests: BTreeMap<String, RequestFn>,
    handler_path: String,
    publisher: Publisher,
    requester: Requester,
    layers: Vec<RouterLayer>,
}

type RouterLayer = Box<dyn FnOnce(axum::Router) -> axum::Router + Send + Sync>;

impl std::fmt::Debug for Echoes {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Echoes")
            .field("events", &self.events.keys())
            .field("requests", &self.requests.keys())
            .finish_non_exhaustive()
    }
}

impl Default for Echoes {
    fn default() -> Self {
        Self::new()
    }
}

impl Echoes {
    pub fn new() -> Self {
        Self {
            pulse: None,
            defaults: SubscribeOptions::default(),
            events: BTreeMap::new(),
            requests: BTreeMap::new(),
            handler_path: DEFAULT_HANDLER_PATH.to_string(),
            publisher: Publisher::default(),
            requester: Requester::default(),
            layers: Vec::new(),
        }
    }

    /// A middleware for the echoes requests only (`POST /echoes-services`), like a guard that
    /// refuses requests from outside the private network. Like `Router::route_layer`, the last
    /// one added runs first.
    pub fn layer<L>(mut self, layer: L) -> Self
    where
        L: tower::Layer<axum::routing::Route> + Clone + Send + Sync + 'static,
        L::Service: tower::Service<axum::extract::Request> + Clone + Send + Sync + 'static,
        <L::Service as tower::Service<axum::extract::Request>>::Response: axum::response::IntoResponse + 'static,
        <L::Service as tower::Service<axum::extract::Request>>::Error: Into<std::convert::Infallible> + 'static,
        <L::Service as tower::Service<axum::extract::Request>>::Future: Send + 'static,
    {
        self.layers.push(Box::new(move |router: axum::Router| router.route_layer(layer)));
        self
    }

    /// The Pulse connection. Without it there are no events (only requests).
    pub fn pulse(mut self, options: ConnectOptions) -> Self {
        self.pulse = Some(options);
        self
    }

    /// Subscription defaults of the Rust echoes (like `pulse.subscription` in JS). The app's
    /// echoes use the app's own defaults from its manifest.
    pub fn subscription_defaults(mut self, defaults: SubscribeOptions) -> Self {
        self.defaults = defaults;
        self
    }

    /// The shared secret of echoes requests, received and sent. Defaults to `echoes_password` /
    /// `ECHOES_PASSWORD` from the process or the Orionjs env file.
    pub fn password(self, password: impl Into<String>) -> Self {
        self.requester.set_password(password.into());
        self
    }

    /// Defaults to `/echoes-services`.
    pub fn handler_path(mut self, path: impl Into<String>) -> Self {
        self.handler_path = path.into();
        self
    }

    /// The echoes URL of a service the [`Requester`] calls, with its handler path
    /// (`http://users:3000/echoes-services`), like `requests.services` in JS.
    pub fn service(self, name: impl Into<String>, url: impl Into<String>) -> Self {
        self.requester.add_service(name.into(), url.into());
        self
    }

    /// An event echo of the topic of `P` ([`EchoEvent::TOPIC`]). `params` is deserialized
    /// from the event's `params`.
    pub fn event<P, F, Fut>(self, handler: F) -> Self
    where
        P: EchoEvent + DeserializeOwned + Send + 'static,
        F: Fn(P, EventContext) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<(), Error>> + Send + 'static,
    {
        self.event_with(EventOptions::default(), handler)
    }

    pub fn event_with<P, F, Fut>(mut self, options: EventOptions, handler: F) -> Self
    where
        P: EchoEvent + DeserializeOwned + Send + 'static,
        F: Fn(P, EventContext) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<(), Error>> + Send + 'static,
    {
        let handler = EventHandler::Single(echo::single_event(handler));
        self.events.insert(P::TOPIC.to_string(), EventEcho { options, handler });
        self
    }

    /// A batch event echo: up to `batch_size` events per call, retried and acknowledged as
    /// one unit (`createEchoBatchEvent` in JS). Needs MongoDB transactions.
    pub fn batch_event<P, F, Fut>(mut self, batch_size: usize, options: EventOptions, handler: F) -> Self
    where
        P: EchoEvent + DeserializeOwned + Send + 'static,
        F: Fn(Vec<BatchItem<P>>) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<(), Error>> + Send + 'static,
    {
        let handler = EventHandler::Batch { batch_size, handler: echo::batch_event(handler) };
        self.events.insert(P::TOPIC.to_string(), EventEcho { options, handler });
        self
    }

    /// A request echo of the method of `P` ([`EchoRequest::METHOD`]). `Error::User` and
    /// `Error::Validation` reach the caller like JS `UserError` and `ValidationError`.
    pub fn request<P, F, Fut>(mut self, handler: F) -> Self
    where
        P: EchoRequest + DeserializeOwned + Send + 'static,
        P::Response: Serialize,
        F: Fn(P) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<P::Response, Error>> + Send + 'static,
    {
        self.requests.insert(P::METHOD.to_string(), echo::request(handler));
        self
    }

    /// The methods of its request echoes ([`EchoRequest::METHOD`]), sorted: to check a service
    /// answers the same requests as its Orionjs app.
    pub fn request_names(&self) -> Vec<String> {
        self.requests.keys().cloned().collect()
    }

    /// The topics of its event echoes ([`EchoEvent::TOPIC`]), sorted.
    pub fn event_names(&self) -> Vec<String> {
        self.events.keys().cloned().collect()
    }

    /// Whether echoes has a Pulse connection, so the host consumes events. Without it the
    /// app keeps consuming its own events.
    pub fn has_pulse(&self) -> bool {
        self.pulse.is_some()
    }

    /// Publishes events once echoes started. Clone it freely.
    pub fn publisher(&self) -> Publisher {
        self.publisher.clone()
    }

    /// Calls the request echoes of other services, with this password and services, also the
    /// ones set after taking it. Works before echoes starts. Clone it freely.
    pub fn requester(&self) -> Requester {
        self.requester.clone()
    }

    /// Connects Pulse and starts consuming the Rust echoes and, with `node`, the app's.
    /// The router answers echoes requests at the handler path.
    pub async fn start(self, node: Option<NodeClient>) -> orionrs_core::Result<(axum::Router, EchoesHandle)> {
        let node = node.map(|node| Arc::new(node) as Arc<dyn NodeHost>);
        self.start_with(node).await
    }

    pub(crate) async fn start_with(
        self,
        node: Option<Arc<dyn NodeHost>>,
    ) -> orionrs_core::Result<(axum::Router, EchoesHandle)> {
        let signature = self.requester.signature();
        let state = requests::RequestsState { echoes: self.requests, signature, node: node.clone() };
        let mut router = requests::router(&self.handler_path, Arc::new(state));
        for layer in self.layers {
            router = layer(router);
        }

        let pulse = match self.pulse {
            Some(options) => Some(Pulse::connect(options).await.internal()?),
            None if !self.events.is_empty() => {
                return Err(Error::internal("Echoes events need a Pulse connection (Echoes::pulse)"));
            }
            None => None,
        };
        let rust_topics: HashSet<String> = self.events.keys().cloned().collect();
        if let Some(pulse) = &pulse {
            if let Err(error) = events::subscribe_rust_echoes(pulse, self.events, &self.defaults).await {
                pulse.close().await;
                return Err(error).internal();
            }
            self.publisher.set(pulse.clone());
        }
        let watcher = node.map(|node| {
            let node_events =
                events::NodeEvents::new(pulse.clone(), node, self.handler_path, rust_topics, self.defaults);
            tokio::spawn(node_events.watch())
        });
        Ok((router, EchoesHandle { pulse, watcher, publisher: self.publisher, requester: self.requester }))
    }
}

pub(crate) fn default_password() -> String {
    if let Some(password) = std::env::var("echoes_password").ok().filter(|password| !password.is_empty()) {
        return password;
    }
    let env = orionrs_env::Env::load().unwrap_or_else(|error| {
        tracing::warn!(%error, "Unable to read the Orionjs env file for the echoes password");
        orionrs_env::Env::default()
    });
    env.get("echoes_password", "ECHOES_PASSWORD").unwrap_or_else(|| {
        tracing::warn!(
            "Warning: no secret key found for echoes requests. Set echoes_password or ECHOES_PASSWORD"
        );
        String::new()
    })
}

/// Running echoes. [`EchoesHandle::stop`] them on shutdown.
pub struct EchoesHandle {
    pulse: Option<Pulse>,
    watcher: Option<JoinHandle<()>>,
    publisher: Publisher,
    requester: Requester,
}

impl std::fmt::Debug for EchoesHandle {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("EchoesHandle").finish_non_exhaustive()
    }
}

impl EchoesHandle {
    pub fn publisher(&self) -> Publisher {
        self.publisher.clone()
    }

    pub fn requester(&self) -> Requester {
        self.requester.clone()
    }

    /// Stops consuming, waits for the running handlers and releases the Pulse leases.
    pub async fn stop(self) {
        if let Some(watcher) = self.watcher {
            watcher.abort();
            let _ = watcher.await;
        }
        if let Some(pulse) = self.pulse {
            pulse.close().await;
        }
    }
}

#[cfg(test)]
mod tests;
