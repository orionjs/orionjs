//! Echo definitions: typed handlers erased into the shapes Pulse and the request router run.

use std::collections::HashMap;
use std::future::Future;
use std::sync::Arc;

use futures_util::FutureExt;
use futures_util::future::BoxFuture;
use orionrs_core::Error;
use orionrs_pulse::bson::{self, Bson, DateTime, Document};
use orionrs_pulse::{HandlerError, ReceivedEvent, SubscribeOptions};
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
pub trait EchoRequest {
    const METHOD: &'static str;
    type Response;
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
/// Properties that are `undefined` (in requests from JS) decode as `null`, which is what the
/// MongoDB driver of Node writes for them, so a filter or update built from the params matches
/// what it matches in Node, and an `Option` is `None`. If that fails (a `#[serde(default)]`
/// field that isn't an `Option`), as if they weren't there.
pub(crate) fn decode_params<P: DeserializeOwned>(name: &str, value: Option<&Bson>) -> Result<P, Error> {
    let params = params_value(value);
    let is_empty = params.as_document().is_some_and(Document::is_empty);
    from_js_bson(params)
        .or_else(|error| if is_empty { bson::from_bson(Bson::Null).map_err(|_| error) } else { Err(error) })
        .map_err(|error| Error::internal(format!("Invalid params for echo {name}: {error}")))
}

/// Decodes a value that came from JS, where `undefined` is `null` (what the MongoDB driver of
/// Node writes for it) or, if that fails, a property that isn't there.
pub(crate) fn from_js_bson<T: DeserializeOwned>(value: Bson) -> Result<T, bson::de::Error> {
    if !has_undefined(&value) {
        return bson::from_bson(value);
    }
    let without = remove_undefined(value.clone(), false);
    bson::from_bson(remove_undefined(value, true)).or_else(|error| bson::from_bson(without).map_err(|_| error))
}

fn has_undefined(value: &Bson) -> bool {
    match value {
        Bson::Undefined => true,
        Bson::Document(document) => document.values().any(has_undefined),
        Bson::Array(items) => items.iter().any(has_undefined),
        _ => false,
    }
}

/// `value` with its `undefined` properties as `null` (`as_null`) or left out. In arrays they
/// are `null`.
fn remove_undefined(value: Bson, as_null: bool) -> Bson {
    match value {
        Bson::Undefined => Bson::Null,
        Bson::Document(document) => Bson::Document(
            document
                .into_iter()
                .filter(|(_, value)| as_null || *value != Bson::Undefined)
                .map(|(key, value)| (key, remove_undefined(value, as_null)))
                .collect(),
        ),
        Bson::Array(items) => Bson::Array(items.into_iter().map(|item| remove_undefined(item, as_null)).collect()),
        value => value,
    }
}

fn event_params<P: DeserializeOwned>(event: &ReceivedEvent) -> Result<P, Error> {
    let params = event.data.as_document().and_then(|data| data.get("params"));
    decode_params(&event.topic, params)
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
pub(crate) type RequestFn =
    Arc<dyn Fn(Option<Bson>) -> BoxFuture<'static, Result<Bson, Error>> + Send + Sync>;

pub(crate) enum EventHandler {
    Single(SingleFn),
    Batch { batch_size: usize, handler: BatchFn },
}

pub(crate) struct EventEcho {
    pub options: EventOptions,
    pub handler: EventHandler,
}

pub(crate) fn single_event<P, F, Fut>(handler: F) -> SingleFn
where
    P: DeserializeOwned + Send + 'static,
    F: Fn(P, EventContext) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = Result<(), Error>> + Send + 'static,
{
    let handler = Arc::new(handler);
    Arc::new(move |event: ReceivedEvent| {
        let handler = handler.clone();
        async move {
            let params = event_params::<P>(&event).map_err(|error| handler_error(&error))?;
            handler(params, EventContext::from_event(&event)).await.map_err(|error| handler_error(&error))
        }
        .boxed()
    })
}

pub(crate) fn batch_event<P, F, Fut>(handler: F) -> BatchFn
where
    P: DeserializeOwned + Send + 'static,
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
                        params: event_params::<P>(event)?,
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

pub(crate) fn request<P, F, Fut>(handler: F) -> RequestFn
where
    P: EchoRequest + DeserializeOwned + Send + 'static,
    P::Response: Serialize,
    F: Fn(P) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = Result<P::Response, Error>> + Send + 'static,
{
    let handler = Arc::new(handler);
    Arc::new(move |params: Option<Bson>| {
        let (handler, method) = (handler.clone(), P::METHOD);
        async move {
            let params = decode_params::<P>(method, params.as_ref())?;
            let result = handler(params).await?;
            bson::to_bson(&result).map_err(|error| {
                Error::internal(format!("Unable to serialize the result of {method}: {error}"))
            })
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
    fn decodes_undefined_properties_like_the_node_driver() {
        let params = Bson::Document(doc! {"experiment_id": Bson::Undefined, "nested": [{"a": Bson::Undefined}]});
        let document: Document = decode_params("echo", Some(&params)).unwrap();
        assert_eq!(document, doc! {"experiment_id": null, "nested": [{"a": null}]});
        let filter: Filter = decode_params("echo", Some(&params)).unwrap();
        assert_eq!(filter, Filter { experiment_id: None, limit: 0 });
        let params = Bson::Document(doc! {"limit": Bson::Undefined});
        let filter: Filter = decode_params("echo", Some(&params)).unwrap();
        assert_eq!(filter, Filter { experiment_id: None, limit: 0 });
    }
}
