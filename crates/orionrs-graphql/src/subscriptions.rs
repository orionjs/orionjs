//! The WebSocket route of subscriptions, like the `/subscriptions` server of
//! `@orion-js/graphql`: `graphql-ws` (`graphql-transport-ws`, what Apollo's `GraphQLWsLink`
//! speaks), and also the older `subscriptions-transport-ws` (`graphql-ws`).

use std::future::Future;
use std::str::FromStr;
use std::sync::Arc;

use async_graphql::http::{WebSocket, WebSocketProtocols, WsMessage};
use async_graphql::{Data, Executor};
use axum::body::Bytes;
use axum::extract::ws::{CloseFrame, Message, WebSocketUpgrade};
use axum::extract::{FromRequestParts, Request};
use axum::http::StatusCode;
use axum::http::header::SEC_WEBSOCKET_PROTOCOL;
use axum::response::{IntoResponse, Response};
use axum::routing::{MethodRouter, get};
use futures_util::{SinkExt, StreamExt, future};
use serde_json::Value;

type BoxFuture<T> = std::pin::Pin<Box<dyn Future<Output = T> + Send>>;
type OnConnectionInit = Arc<dyn Fn(Value) -> BoxFuture<Data> + Send + Sync>;

/// The route that serves the subscriptions of a schema over WebSocket. Mount it on
/// `/subscriptions`, where Orionjs serves them:
///
/// ```no_run
/// # fn run(schema: async_graphql::Schema<async_graphql::EmptyMutation, async_graphql::EmptyMutation, async_graphql::EmptySubscription>, jwt: orionrs::JwtConfig) {
/// use orionrs::prelude::*;
///
/// #[derive(serde::Deserialize)]
/// struct Claims {
///     sub: String,
/// }
///
/// let subscriptions = orionrs_graphql::Subscriptions::new(schema).on_connection_init(move |params| {
///     let jwt = jwt.clone();
///     async move {
///         // `setGetWebsockerViewer` in JS: the viewer from `connectionParams`.
///         let mut data = async_graphql::Data::default();
///         let token = params.get("jwt").and_then(|token| token.as_str());
///         if let Some(claims) = token.and_then(|token| jwt.decode::<Claims>(token).ok()) {
///             data.insert(claims);
///         }
///         data
///     }
/// });
/// let routes: Router = Router::new().route("/subscriptions", subscriptions.route());
/// # }
/// ```
pub struct Subscriptions<E> {
    executor: E,
    on_connection_init: OnConnectionInit,
}

impl<E> std::fmt::Debug for Subscriptions<E> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("Subscriptions").finish_non_exhaustive()
    }
}

impl<E> Clone for Subscriptions<E>
where
    E: Clone,
{
    fn clone(&self) -> Self {
        Self { executor: self.executor.clone(), on_connection_init: self.on_connection_init.clone() }
    }
}

impl<E: Executor + Clone> Subscriptions<E> {
    pub fn new(executor: E) -> Self {
        Self { executor, on_connection_init: Arc::new(|_| Box::pin(future::ready(Data::default()))) }
    }

    /// The data of a connection from the `connectionParams` the client sent (the JWT, in
    /// Orionjs apps), available to its subscriptions with `context.data_opt()`. Like Orionjs, a
    /// connection whose viewer can't be read is still accepted, without one; its
    /// subscriptions decide what it may see.
    pub fn on_connection_init<F, Fut>(mut self, callback: F) -> Self
    where
        F: Fn(Value) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Data> + Send + 'static,
    {
        self.on_connection_init = Arc::new(move |params| Box::pin(callback(params)));
        self
    }

    /// The `GET` route that upgrades to the WebSocket.
    pub fn route<S: Clone + Send + Sync + 'static>(self) -> MethodRouter<S> {
        get(move |request: Request| {
            let subscriptions = self.clone();
            async move { subscriptions.upgrade(request).await }
        })
    }

    async fn upgrade(self, request: Request) -> Response {
        let protocol = request
            .headers()
            .get_all(SEC_WEBSOCKET_PROTOCOL)
            .iter()
            .filter_map(|value| value.to_str().ok())
            .flat_map(|value| value.split(','))
            .find_map(|protocol| WebSocketProtocols::from_str(protocol.trim()).ok());
        let Some(protocol) = protocol else {
            return (StatusCode::BAD_REQUEST, "Unsupported WebSocket subprotocol").into_response();
        };
        let (mut parts, _) = request.into_parts();
        let upgrade = match WebSocketUpgrade::from_request_parts(&mut parts, &()).await {
            Ok(upgrade) => upgrade,
            Err(rejection) => return rejection.into_response(),
        };
        upgrade
            .protocols([protocol.sec_websocket_protocol()])
            .on_upgrade(move |socket| self.serve(socket, protocol))
    }

    async fn serve(self, socket: axum::extract::ws::WebSocket, protocol: WebSocketProtocols) {
        let (mut sink, stream) = socket.split();
        let input = stream.take_while(|message| future::ready(message.is_ok())).filter_map(|message| {
            future::ready(match message {
                Ok(Message::Text(text)) => Some(Bytes::copy_from_slice(text.as_bytes())),
                Ok(Message::Binary(bytes)) => Some(bytes),
                _ => None,
            })
        });
        let on_connection_init = self.on_connection_init;
        let mut output = WebSocket::new(self.executor, input, protocol)
            .on_connection_init(move |params| {
                let data = on_connection_init(params);
                async move { Ok(data.await) }
            })
            .map(|message| match message {
                WsMessage::Text(text) => Message::Text(text.into()),
                WsMessage::Close(code, reason) => Message::Close(Some(CloseFrame { code, reason: reason.into() })),
            });
        while let Some(message) = output.next().await {
            if sink.send(message).await.is_err() {
                break;
            }
        }
    }
}
