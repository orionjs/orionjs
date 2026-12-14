//! Echo definitions: typed handlers erased into the shapes Pulse and the request router run.

use std::collections::HashMap;
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use futures_util::FutureExt;
use futures_util::future::BoxFuture;
use orionrs_core::Error;
use orionrs_pulse::bson::{self, Bson, DateTime, Document};
use orionrs_pulse::{HandlerError, ReceivedEvent, SubscribeOptions};
use prost::Message;
use serde::Serialize;
use serde::de::DeserializeOwned;

/// The params of an event, named after its topic. Publishers and echoes share the type, so
/// they can't disagree on the topic or the params.
///
/// ```
/// #[derive(serde::Serialize, serde::Deserialize)]
/// #[serde(rename_all = "camelCase")]
/// struct UserCreated {
///     user_id: String,
/// }
///
/// impl orionrs_echoes::EchoEvent for UserCreated {
///     const TOPIC: &'static str = "user.created";
/// }
/// ```
pub trait EchoEvent {
    const TOPIC: &'static str;
}

/// The params of a request echo, named after its method, and what it answers.
///
/// ```
/// #[derive(serde::Deserialize)]
/// #[serde(rename_all = "camelCase")]
/// struct GetUser {
///     user_id: String,
/// }
///
/// #[derive(serde::Serialize)]
/// struct User {
///     name: String,
/// }
///
/// impl orionrs_echoes::EchoRequest for GetUser {
///     const METHOD: &'static str = "getUser";
///     type Response = User;
/// }
/// ```
///
/// The caller's side of a request can also say where it goes and how it's called, so every
/// caller makes the same call: [`crate::Requester::send`] sends it to `SERVICE`, and `RETRIES`
/// and `TIMEOUT` apply to it unless the requester set its own ([`crate::Requester::retries`]
/// and [`crate::Requester::timeout`], for a caller that can't wait).
///
/// ```no_run
/// # async fn run(requester: orionrs_echoes::Requester) -> orionrs_core::Result<()> {
/// use std::time::Duration;
///
/// #[derive(serde::Serialize)]
/// #[serde(rename_all = "camelCase")]
/// struct GetUser {
///     user_id: String,
/// }
///
/// #[derive(serde::Deserialize)]
/// struct User {
///     name: String,
/// }
///
/// impl orionrs_echoes::EchoRequest for GetUser {
///     const METHOD: &'static str = "getUser";
///     type Response = User;
///     const SERVICE: Option<&'static str> = Some("users");
///     const RETRIES: Option<u32> = Some(3);
///     const TIMEOUT: Option<Duration> = Some(Duration::from_secs(10));
/// }
///
/// let user = requester.send(&GetUser { user_id: "1".into() }).await?;
/// // Fewer retries and a shorter timeout on a path that can't wait:
/// let user = requester.retries(0).timeout(Duration::from_secs(2)).send(&GetUser { user_id: "1".into() }).await?;
/// # let _ = user.name;
/// # Ok(()) }
/// ```
pub trait EchoRequest {
    const METHOD: &'static str;
    type Response;
    /// The service [`crate::Requester::send`] sends it to: a name from
    /// [`crate::Echoes::service`] or a URL.
    const SERVICE: Option<&'static str> = None;
    /// Retries of a failed call, unless the requester set its own ([`crate::Requester::retries`]).
    const RETRIES: Option<u32> = None;
    /// The time limit of each call, unless the requester set its own ([`crate::Requester::timeout`]).
    const TIMEOUT: Option<Duration> = None;
}

/// A request echo answer that can be `undefined`, like a JS handler that returns nothing:
/// `Some` answers the value and `None` answers `undefined` (a plain `Option` answers `null`).
///
/// ```
/// #[derive(serde::Deserialize)]
/// struct FindName {
///     id: String,
/// }
///
/// impl orionrs_echoes::EchoRequest for FindName {
///     const METHOD: &'static str = "findName";
///     type Response = orionrs_echoes::OrUndefined<String>;
/// }
///
/// let echoes = orionrs_echoes::Echoes::new().request(|params: FindName| async move {
///     Ok(orionrs_echoes::OrUndefined(Some(params.id).filter(|id| !id.is_empty())))
/// });
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OrUndefined<T>(pub Option<T>);

impl<T> From<Option<T>> for OrUndefined<T> {
    fn from(value: Option<T>) -> Self {
        Self(value)
    }
}

impl<T: Serialize> Serialize for OrUndefined<T> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match &self.0 {
            Some(value) => value.serialize(serializer),
            None => Bson::Undefined.serialize(serializer),
        }
    }
}

/// Per-event settings, like `createEchoEvent` options in JS.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EventOptions {
    /// Version of the persisted Pulse subscription settings. Higher versions win.
    pub config_version: Option<i64>,
    /// Maximum simultaneous handler runs for this event in this process.
    pub max_concurrency: Option<usize>,
    /// Retries before the delivery is dead-lettered (Pulse `maxRetries`).
    pub attempts_before_dead_letter: Option<i64>,
}

impl EventOptions {
    /// The subscription defaults, overridden by these settings.
    pub(crate) fn apply(&self, defaults: &SubscribeOptions) -> SubscribeOptions {
        SubscribeOptions {
            config_version: self.config_version.or(defaults.config_version),
            max_retries: self.attempts_before_dead_letter.or(defaults.max_retries),
            max_concurrency: self.max_concurrency.or(defaults.max_concurrency),
            ..defaults.clone()
        }
    }
}

/// What a Rust event handler receives besides its params, like the JS `context`.
#[derive(Clone, Debug)]
pub struct EventContext {
    pub event_id: String,
    pub topic: String,
    /// Consumer group of the service that published the event.
    pub publisher: Option<String>,
    pub headers: Option<HashMap<String, String>>,
    pub created_at: DateTime,
    /// 1 on the first attempt.
    pub attempt: i64,
    /// The whole event payload, `{params}`.
    pub data: Bson,
}

impl EventContext {
    fn from_event(event: &ReceivedEvent) -> Self {
        Self {
            event_id: event.id.clone(),
            topic: event.topic.clone(),
            publisher: event.publisher.clone(),
            headers: event.headers.clone(),
            created_at: event.created_at,
            attempt: event.attempt,
            data: event.data.clone(),
        }
    }
}

/// One event of a batch.
#[derive(Clone, Debug)]
pub struct BatchItem<P> {
    pub params: P,
    pub context: EventContext,
}

/// `params ?? {}`, like JS echoes.
fn params_value(value: Option<&Bson>) -> Bson {
    match value {
        None | Some(Bson::Null | Bson::Undefined) => Bson::Document(Document::new()),
        Some(value) => value.clone(),
    }
}

/// `{}` also decodes as a unit struct, which publishes `null`.
///
/// Properties that are `undefined` (in requests from JS) stay `Bson::Undefined` in `Bson` and
/// `Document` params, so a handler that reads them raw tells them apart from `null` like in JS.
/// Typed params read them as `null` (`None`), or as not there for a `#[serde(default)]` field
/// that isn't an `Option`.
pub(crate) fn decode_params<P: DeserializeOwned>(name: &str, value: Option<&Bson>) -> Result<P, Error> {
    let params = params_value(value);
    let is_empty = params.as_document().is_some_and(Document::is_empty);
    crate::js::from_js_bson(params)
        .or_else(|error| if is_empty { bson::from_bson(Bson::Null).map_err(|_| error) } else { Err(error) })
        .map_err(|error| Error::internal(format!("Invalid params for echo {name}: {error}")))
}

pub(crate) fn json_params<P: DeserializeOwned>(event: &ReceivedEvent) -> Result<P, Error> {
    if crate::protobuf::is_protobuf_event(event) {
        return Err(Error::internal(format!("Event for topic {} is encoded as protobuf, expected BSON", event.topic)));
    }
    bson_params(event)
}

fn bson_params<P: DeserializeOwned>(event: &ReceivedEvent) -> Result<P, Error> {
    let params = event.data.as_document().and_then(|data| data.get("params"));
    decode_params(&event.topic, params)
}

pub(crate) fn protobuf_params<P: Message + Default>(event: &ReceivedEvent) -> Result<P, Error> {
    if !crate::protobuf::is_protobuf_event(event) {
        return Err(Error::internal(format!("Expected protobuf content-type for topic {}", event.topic)));
    }
    binary_params(event)
}

fn binary_params<P: Message + Default>(event: &ReceivedEvent) -> Result<P, Error> {
    let Some(bytes) = event.data.as_document().and_then(|data| data.get_binary_generic("params").ok()) else {
        return Err(Error::internal(format!("Expected binary protobuf params for topic {}", event.topic)));
    };
    P::decode(bytes.as_slice())
        .map_err(|error| Error::internal(format!("Invalid protobuf params for echo {}: {error}", event.topic)))
}

pub(crate) fn dual_params<P: DeserializeOwned + Message + Default>(event: &ReceivedEvent) -> Result<P, Error> {
    if crate::protobuf::is_protobuf_event(event) { binary_params(event) } else { bson_params(event) }
}

/// The JS error an echoes `Error` corresponds to, as Pulse records it.
pub(crate) fn handler_error(error: &Error) -> HandlerError {
    let name = match *error {
        Error::User { .. } => "UserError",
        Error::Validation { .. } => "ValidationError",
        Error::Permissions { .. } => "PermissionsError",
        Error::Auth(_) => "AuthError",
        Error::Internal(_) => "Error",
    };
    HandlerError::new(name, error.message())
}

pub(crate) type HandlerResult = Result<(), HandlerError>;
pub(crate) type SingleFn = Arc<dyn Fn(ReceivedEvent) -> BoxFuture<'static, HandlerResult> + Send + Sync>;
pub(crate) type BatchFn = Arc<dyn Fn(Vec<ReceivedEvent>) -> BoxFuture<'static, HandlerResult> + Send + Sync>;
/// A JSON request echo: its params in, the JSON body of its answer (`{"result":"…"}`) out.
pub(crate) type JsonRequestFn =
    Arc<dyn Fn(Option<Bson>) -> BoxFuture<'static, Result<String, Error>> + Send + Sync>;
/// A Protobuf request echo: raw prost-encoded params in, raw prost-encoded response out.
pub(crate) type ProtobufRequestFn =
    Arc<dyn Fn(Vec<u8>) -> BoxFuture<'static, Result<Vec<u8>, Error>> + Send + Sync>;

/// A registered request echo, supporting JSON, binary Protobuf, or both simultaneously.
pub(crate) struct RequestEcho {
    pub json: Option<JsonRequestFn>,
    pub protobuf: Option<ProtobufRequestFn>,
}

pub(crate) enum EventHandler {
    Single(SingleFn),
    Batch { batch_size: usize, handler: BatchFn },
}

pub(crate) struct EventEcho {
    pub options: EventOptions,
    pub handler: EventHandler,
}

pub(crate) fn single_event<P, F, Fut>(handler: F, decode: fn(&ReceivedEvent) -> Result<P, Error>) -> SingleFn
where
    P: Send + 'static,
    F: Fn(P, EventContext) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = Result<(), Error>> + Send + 'static,
{
    let handler = Arc::new(handler);
    Arc::new(move |event: ReceivedEvent| {
        let handler = handler.clone();
        async move {
            let params = decode(&event).map_err(|error| handler_error(&error))?;
            handler(params, EventContext::from_event(&event)).await.map_err(|error| handler_error(&error))
        }
        .boxed()
    })
}

pub(crate) fn batch_event<P, F, Fut>(handler: F, decode: fn(&ReceivedEvent) -> Result<P, Error>) -> BatchFn
where
    P: Send + 'static,
    F: Fn(Vec<BatchItem<P>>) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = Result<(), Error>> + Send + 'static,
{
    let handler = Arc::new(handler);
    Arc::new(move |events: Vec<ReceivedEvent>| {
        let handler = handler.clone();
        async move {
            let items = events
                .iter()
                .map(|event| {
                    Ok(BatchItem {
                        params: decode(event)?,
                        context: EventContext::from_event(event),
                    })
                })
                .collect::<Result<Vec<_>, Error>>()
                .map_err(|error| handler_error(&error))?;
            handler(items).await.map_err(|error| handler_error(&error))
        }
        .boxed()
    })
}

pub(crate) fn json_request<P, F, Fut>(handler: Arc<F>) -> JsonRequestFn
where
    P: EchoRequest + DeserializeOwned + Send + 'static,
    P::Response: Serialize,
    F: Fn(P) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = Result<P::Response, Error>> + Send + 'static,
{
    Arc::new(move |params: Option<Bson>| {
        let (handler, method) = (handler.clone(), P::METHOD);
        async move {
            let params = decode_params::<P>(method, params.as_ref())?;
            let result = handler(params).await?;
            crate::js::result_body(&result).map_err(|error| {
                Error::internal(format!("Unable to serialize the result of {method}: {error}"))
            })
        }
        .boxed()
    })
}

pub(crate) fn proto_request<P, F, Fut>(handler: Arc<F>) -> ProtobufRequestFn
where
    P: EchoRequest + Message + Default + Send + 'static,
    P::Response: Message,
    F: Fn(P) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = Result<P::Response, Error>> + Send + 'static,
{
    Arc::new(move |bytes: Vec<u8>| {
        let (handler, method) = (handler.clone(), P::METHOD);
        async move {
            let params = P::decode(bytes.as_slice())
                .map_err(|error| Error::internal(format!("Invalid protobuf params for echo {method}: {error}")))?;
            let result = handler(params).await?;
            Ok(result.encode_to_vec())
        }
        .boxed()
    })
}

#[cfg(test)]
mod tests {
    use orionrs_pulse::bson::{Bson, Document, doc};

    use super::decode_params;

    #[derive(serde::Deserialize, Debug, PartialEq)]
    struct Filter {
        experiment_id: Option<String>,
        #[serde(default)]
        limit: i32,
    }

    /// `{experimentId: undefined}` from JS.
    #[test]
    fn decodes_undefined_properties_like_js() {
        let params = Bson::Document(doc! {"experiment_id": Bson::Undefined, "nested": [{"a": Bson::Undefined}]});
        let document: Document = decode_params("echo", Some(&params)).unwrap();
        assert_eq!(document, doc! {"experiment_id": Bson::Undefined, "nested": [{"a": Bson::Undefined}]});
        let filter: Filter = decode_params("echo", Some(&params)).unwrap();
        assert_eq!(filter, Filter { experiment_id: None, limit: 0 });
        let params = Bson::Document(doc! {"limit": Bson::Undefined});
        let filter: Filter = decode_params("echo", Some(&params)).unwrap();
        assert_eq!(filter, Filter { experiment_id: None, limit: 0 });
    }
}
