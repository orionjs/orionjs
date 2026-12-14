//! Orionjs echoes in Rust.
//!
//! The default wire format matches `@orion-js/echoes`. For a gradual switch to binary Protobuf,
//! use [`Echoes::dual_request`] and [`Echoes::dual_event`] before switching senders to
//! [`Requester::send_protobuf`] and [`Publisher::publish_protobuf`].
//!
//! - **Events** are consumed through Pulse ([`orionrs_pulse`]), with the retries and dead
//!   letters of JS.
//! - **Requests** (`POST /echoes-services`) run the request echoes. Same signature, wire format
//!   and answers as JS.
//! - **Calls to other services** go through a [`Requester`] (`request()` in JS), with the
//!   same password and the URLs of [`Echoes::service`].
//!
//! ```no_run
//! # async fn run(db: orionrs_pulse::mongodb::Database) -> orionrs_core::Result<()> {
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
//! let (router, handle) = echoes.start().await?;
//! publisher.publish(&UserCreated { user_id: "1".into() }).await?;
//! // serve `router` ... then:
//! handle.stop().await;
//! # Ok(()) }
//! ```

mod api;
mod dns;
mod echo;
mod events;
pub mod js;
mod protobuf;
mod publisher;
mod registry;
mod requester;
mod requests;

use std::collections::BTreeMap;
use std::future::Future;
use std::sync::Arc;

use orionrs_core::{Error, ResultExt};
use orionrs_pulse::{ConnectOptions, Pulse, SubscribeOptions};
use prost::Message;
use serde::Serialize;
use serde::de::DeserializeOwned;

pub use api::EchoDispatcher;
pub use echo::{BatchItem, EchoEvent, EchoRequest, EventContext, EventOptions, OrUndefined};
#[doc(hidden)]
pub use orionrs_core::Result as EchoResult;
pub use orionrs_pulse;
pub use prost;
pub use publisher::Publisher;
pub use registry::{EchoApi, RequestContract};
pub use requester::Requester;

use echo::{EventEcho, EventHandler, RequestEcho};
use registry::RequestRegistry;

const DEFAULT_HANDLER_PATH: &str = "/echoes-services";

/// The echoes of the app: build it, then [`Echoes::start`] it.
pub struct Echoes {
    pulse: Option<ConnectOptions>,
    defaults: SubscribeOptions,
    events: BTreeMap<String, EventEcho>,
    requests: RequestRegistry,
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
            .field("requests", &self.request_names())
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
            requests: RequestRegistry::default(),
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

    /// Subscription defaults of its event echoes (like `pulse.subscription` in JS).
    pub fn subscription_defaults(mut self, defaults: SubscribeOptions) -> Self {
        self.defaults = defaults;
        self
    }

    /// The shared secret of echoes requests, received and sent. Defaults to `echoes_password` /
    /// `ECHOES_PASSWORD` from the process or the Orionjs env file. Without one, request echoes
    /// don't start and the requester doesn't call.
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
        let handler = EventHandler::Single(echo::single_event(handler, echo::json_params));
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
        let handler = EventHandler::Batch { batch_size, handler: echo::batch_event(handler, echo::json_params) };
        self.events.insert(P::TOPIC.to_string(), EventEcho { options, handler });
        self
    }

    /// A binary Protobuf event echo of the topic of `P` ([`EchoEvent::TOPIC`]). Decodes
    /// `Bson::Binary` payloads published with [`Publisher::publish_protobuf`].
    pub fn protobuf_event<P, F, Fut>(self, handler: F) -> Self
    where
        P: EchoEvent + Message + Default + Send + 'static,
        F: Fn(P, EventContext) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<(), Error>> + Send + 'static,
    {
        self.protobuf_event_with(EventOptions::default(), handler)
    }

    /// Like [`Self::protobuf_event`] with per-topic subscription settings.
    pub fn protobuf_event_with<P, F, Fut>(mut self, options: EventOptions, handler: F) -> Self
    where
        P: EchoEvent + Message + Default + Send + 'static,
        F: Fn(P, EventContext) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<(), Error>> + Send + 'static,
    {
        let handler = EventHandler::Single(echo::single_event(handler, echo::protobuf_params));
        self.events.insert(P::TOPIC.to_string(), EventEcho { options, handler });
        self
    }

    /// A binary Protobuf batch event echo: up to `batch_size` events per call. Needs MongoDB transactions.
    pub fn protobuf_batch_event<P, F, Fut>(mut self, batch_size: usize, options: EventOptions, handler: F) -> Self
    where
        P: EchoEvent + Message + Default + Send + 'static,
        F: Fn(Vec<BatchItem<P>>) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<(), Error>> + Send + 'static,
    {
        let handler = EventHandler::Batch { batch_size, handler: echo::batch_event(handler, echo::protobuf_params) };
        self.events.insert(P::TOPIC.to_string(), EventEcho { options, handler });
        self
    }

    /// An event echo that accepts both legacy BSON/JSON events and binary Protobuf events on
    /// the same topic (dispatched per event by the `content-type` header). Use during gradual
    /// migration before switching all publishers to Protobuf.
    pub fn dual_event<P, F, Fut>(self, handler: F) -> Self
    where
        P: EchoEvent + DeserializeOwned + Message + Default + Send + 'static,
        F: Fn(P, EventContext) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<(), Error>> + Send + 'static,
    {
        self.dual_event_with(EventOptions::default(), handler)
    }

    /// Like [`Self::dual_event`] with per-topic subscription settings.
    pub fn dual_event_with<P, F, Fut>(mut self, options: EventOptions, handler: F) -> Self
    where
        P: EchoEvent + DeserializeOwned + Message + Default + Send + 'static,
        F: Fn(P, EventContext) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<(), Error>> + Send + 'static,
    {
        let handler = EventHandler::Single(echo::single_event(handler, echo::dual_params));
        self.events.insert(P::TOPIC.to_string(), EventEcho { options, handler });
        self
    }

    /// A batch event echo that accepts both legacy BSON/JSON events and binary Protobuf events,
    /// including mixed batches during rolling deploys. Needs MongoDB transactions.
    pub fn dual_batch_event<P, F, Fut>(
        mut self,
        batch_size: usize,
        options: EventOptions,
        handler: F,
    ) -> Self
    where
        P: EchoEvent + DeserializeOwned + Message + Default + Send + 'static,
        F: Fn(Vec<BatchItem<P>>) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<(), Error>> + Send + 'static,
    {
        let handler = EventHandler::Batch { batch_size, handler: echo::batch_event(handler, echo::dual_params) };
        self.events.insert(P::TOPIC.to_string(), EventEcho { options, handler });
        self
    }

    /// Check an API's request handlers at [`Self::start`], before connecting to Pulse.
    /// Call once per API or once for a group of APIs, before or after registering handlers.
    /// Each declared method must have the matching input type and support JSON, plus
    /// Protobuf when marked `dual`. Extra methods are allowed for a gradual migration.
    ///
    /// Strict mode rejects duplicate declarations and duplicate handlers anywhere on this
    /// endpoint, including for extra methods. Without it the last handler wins as in 5.8.
    pub fn strict_requests<A: EchoApi>(mut self) -> Self {
        self.requests.require::<A>();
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
        let echo = RequestEcho { json: Some(echo::json_request(Arc::new(handler))), protobuf: None };
        self.requests.insert::<P>(echo);
        self
    }

    /// A request echo that serves both legacy JSON (`application/json`) and binary Protobuf
    /// (`application/x-protobuf`) callers on the same method, selected per request by
    /// `Content-Type`. Use during gradual migration while legacy callers still send JSON.
    pub fn dual_request<P, F, Fut>(mut self, handler: F) -> Self
    where
        P: EchoRequest + DeserializeOwned + Message + Default + Send + 'static,
        P::Response: Serialize + Message,
        F: Fn(P) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<P::Response, Error>> + Send + 'static,
    {
        let handler = Arc::new(handler);
        let echo = RequestEcho {
            json: Some(echo::json_request(handler.clone())),
            protobuf: Some(echo::proto_request(handler)),
        };
        self.requests.insert::<P>(echo);
        self
    }

    /// A binary Protobuf-only request echo (`Content-Type: application/x-protobuf`) of the
    /// method of `P` ([`EchoRequest::METHOD`]). Does not require `serde`.
    pub fn protobuf_request<P, F, Fut>(mut self, handler: F) -> Self
    where
        P: EchoRequest + Message + Default + Send + 'static,
        P::Response: Message,
        F: Fn(P) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<P::Response, Error>> + Send + 'static,
    {
        let echo = RequestEcho { json: None, protobuf: Some(echo::proto_request(Arc::new(handler))) };
        self.requests.insert::<P>(echo);
        self
    }

    /// The methods of its request echoes ([`EchoRequest::METHOD`]), sorted: to check a service
    /// answers the same requests as its Orionjs app.
    pub fn request_names(&self) -> Vec<String> {
        self.requests.names()
    }

    /// The topics of its event echoes ([`EchoEvent::TOPIC`]), sorted.
    pub fn event_names(&self) -> Vec<String> {
        self.events.keys().cloned().collect()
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

    /// Connects Pulse and starts consuming its event echoes. The router answers its request
    /// echoes at the handler path, and is empty without request echoes. Request echoes need a
    /// password ([`Echoes::password`]).
    pub async fn start(self) -> orionrs_core::Result<(axum::Router, EchoesHandle)> {
        let handlers = self.requests.into_handlers()?;
        let router = if handlers.is_empty() {
            axum::Router::new()
        } else {
            let signature = self.requester.signature()?;
            let state = requests::RequestsState { echoes: handlers, signature };
            let mut router = requests::router(&self.handler_path, Arc::new(state));
            for layer in self.layers {
                router = layer(router);
            }
            router
        };

        let pulse = match self.pulse {
            Some(options) => Some(Pulse::connect(options).await.internal()?),
            None if !self.events.is_empty() => {
                return Err(Error::internal("Echoes events need a Pulse connection (Echoes::pulse)"));
            }
            None => None,
        };
        if let Some(pulse) = &pulse {
            if let Err(error) = events::subscribe(pulse, self.events, &self.defaults).await {
                pulse.close().await;
                return Err(error).internal();
            }
            self.publisher.set(pulse.clone());
        }
        Ok((router, EchoesHandle { pulse, publisher: self.publisher, requester: self.requester }))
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
        if let Some(pulse) = self.pulse {
            pulse.close().await;
        }
    }
}

#[cfg(test)]
mod tests;
