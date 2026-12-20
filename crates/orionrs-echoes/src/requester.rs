//! Echoes request client for binary Protobuf and Orionjs-compatible JSON.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::time::Duration;

use http_body_util::{BodyExt, Full};
use hyper::body::Bytes;
use hyper::header::{CONTENT_TYPE, LOCATION, USER_AGENT};
use hyper::{Request, Uri};
use hyper_rustls::HttpsConnector;
use hyper_util::client::legacy::Client;
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::rt::{TokioExecutor, TokioTimer};
use orionrs_core::{Error, ResultExt, ValidationCode};
use orionrs_pulse::bson::{self, Bson, DateTime};
use prost::Message;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::dns::CachedResolver;
use crate::echo::EchoRequest;
use crate::js;
use crate::protobuf::{self, ProtoError, ProtoPayload, ProtoRequest, ProtoResponse};

/// The JS client follows up to 5 redirects and waits 200 ms between retries.
const MAX_REDIRECTS: usize = 5;
const RETRY_DELAY: Duration = Duration::from_millis(200);

type HttpClient = Client<HttpsConnector<HttpConnector<CachedResolver>>, Full<Bytes>>;

/// Idle connections kept per service, and how long. Each keeps its read buffer (up to the
/// largest answer it read), so a burst left many of them holding memory.
const MAX_IDLE_PER_HOST: usize = 32;
const IDLE_TIMEOUT: Duration = Duration::from_secs(30);

/// A service that doesn't accept the connection fails fast instead of waiting for the OS (a
/// minute or more), and TCP keepalive finds the pooled connections a peer dropped silently.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const TCP_KEEPALIVE: Duration = Duration::from_secs(60);

/// What the requesters of one [`crate::Echoes`] share: [`crate::Echoes::password`] and
/// [`crate::Echoes::service`] write it, so it doesn't matter when the requester was taken.
#[derive(Default)]
struct Shared {
    settings: RwLock<Settings>,
    http: Mutex<Option<HttpClient>>,
}

#[derive(Default)]
struct Settings {
    /// Set by [`crate::Echoes::password`], or the default one once read.
    password: Option<String>,
    /// Derived from the password on the first request, or when echoes starts.
    signature: Option<String>,
    services: BTreeMap<String, String>,
}

impl Settings {
    /// `getServiceURL`: a service starting with `http` is the URL itself.
    fn url(&self, service: &str) -> Result<String, Error> {
        if service.starts_with("http") {
            return Ok(service.to_string());
        }
        self.services
            .get(service)
            .filter(|url| !url.is_empty())
            .cloned()
            .ok_or_else(|| Error::internal(format!("No URL found in echoes config for service {service}")))
    }
}

/// Calls the request echoes of other services (`request()` in JS), Orionjs or orionrs. Cheap to
/// clone. It uses the password and services of the [`crate::Echoes`] it came from, and works
/// right away: before the app runs (to load something at boot) or without starting echoes at
/// all, in a service that only calls others.
///
/// A remote `UserError` or `ValidationError` comes back as [`Error::User`] or
/// [`Error::Validation`], so a handler that returns it with `?` answers its own caller like
/// JS would. Any other error the service answered (including a `PermissionsError`) is an
/// [`Error::Internal`] with its message, `Echoes request error calling users/getUser: ...`, and
/// a call that got no answer (a connection error, a non-2xx status, a timeout) is
/// `Echoes request network error calling users/getUser: ...`, like in JS.
///
/// ```no_run
/// # async fn run() -> orionrs_core::Result<()> {
/// use std::time::Duration;
/// use orionrs_echoes::{EchoRequest, Echoes};
/// use prost::Message;
///
/// #[derive(Clone, PartialEq, Message)]
/// struct GetUser {
///     #[prost(string, tag = "1")]
///     user_id: String,
/// }
///
/// #[derive(Clone, PartialEq, Message)]
/// struct User {
///     #[prost(string, tag = "1")]
///     name: String,
/// }
///
/// impl EchoRequest for GetUser {
///     const METHOD: &'static str = "getUser";
///     type Response = User;
/// }
///
/// let echoes = Echoes::new().service("users", "http://users:3000/echoes-services");
/// let requester = echoes.requester().retries(2).timeout(Duration::from_secs(5));
/// let user = requester.request("users", &GetUser { user_id: "1".into() }).await?;
/// # let _ = user.name;
/// # Ok(()) }
/// ```
#[derive(Clone, Default)]
pub struct Requester {
    shared: Arc<Shared>,
    /// Set with [`Requester::retries`]; otherwise the request's, or 0.
    retries: Option<u32>,
    timeout: Option<Duration>,
}

impl std::fmt::Debug for Requester {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Requester")
            .field("retries", &self.retries)
            .field("timeout", &self.timeout)
            .finish_non_exhaustive()
    }
}

type Decoder<T> = fn(u16, Option<&str>, &[u8]) -> Result<T, Failure>;

enum Hop<T> {
    Redirect(String),
    Answer(T),
}

/// Why a call failed: it got no answer, or the service answered an error.
enum Failure {
    /// Retryable failure while fetching or parsing the outer envelope.
    Retryable(String),
    Network(String),
    Remote(Error),
}

fn destination<P: EchoRequest>() -> Result<&'static str, Error> {
    P::SERVICE.ok_or_else(|| Error::internal(format!("Echo request {} has no service (EchoRequest::SERVICE)", P::METHOD)))
}

impl Requester {
    pub(crate) fn set_password(&self, password: String) {
        let mut settings = self.shared.settings.write().unwrap_or_else(PoisonError::into_inner);
        settings.password = Some(password);
        settings.signature = None;
    }

    pub(crate) fn add_service(&self, name: String, url: String) {
        let mut settings = self.shared.settings.write().unwrap_or_else(PoisonError::into_inner);
        settings.services.insert(name, url);
    }

    /// The signature of the password, the default one (`echoes_password`) when none was set.
    /// An empty password is an error: its signature is a public constant.
    pub(crate) fn signature(&self) -> Result<String, Error> {
        let mut settings = self.shared.settings.write().unwrap_or_else(PoisonError::into_inner);
        if let Some(signature) = &settings.signature {
            return Ok(signature.clone());
        }
        let password = settings.password.get_or_insert_with(crate::default_password);
        if password.is_empty() {
            return Err(Error::internal(
                "The echoes password is missing: set echoes_password or ECHOES_PASSWORD, or Echoes::password",
            ));
        }
        let signature = crate::requests::get_signature(password);
        settings.signature = Some(signature.clone());
        Ok(signature)
    }

    fn http(&self) -> Result<HttpClient, Error> {
        let mut http = self.shared.http.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(client) = &*http {
            return Ok(client.clone());
        }
        let mut http_connector = HttpConnector::new_with_resolver(CachedResolver::new());
        http_connector.enforce_http(false);
        http_connector.set_connect_timeout(Some(CONNECT_TIMEOUT));
        http_connector.set_keepalive(Some(TCP_KEEPALIVE));
        let connector = hyper_rustls::HttpsConnectorBuilder::new()
            .with_provider_and_webpki_roots(crypto_provider())
            .internal()?
            .https_or_http()
            .enable_http1()
            .wrap_connector(http_connector);
        let client = Client::builder(TokioExecutor::new())
            .pool_max_idle_per_host(MAX_IDLE_PER_HOST)
            .pool_idle_timeout(IDLE_TIMEOUT)
            .pool_timer(TokioTimer::new())
            .build(connector);
        *http = Some(client.clone());
        Ok(client)
    }

    /// Retries of a failed HTTP call (a network error, a non-2xx status or a timeout), 200 ms
    /// apart. Defaults to the request's [`EchoRequest::RETRIES`], or 0 like JS. Errors answered
    /// by the service are not retried.
    pub fn retries(mut self, retries: u32) -> Self {
        self.retries = Some(retries);
        self
    }

    /// The time limit of each HTTP call. Defaults to the request's [`EchoRequest::TIMEOUT`], or
    /// no limit like JS.
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = Some(timeout);
        self
    }

    /// Sends a binary Protobuf request to [`EchoRequest::SERVICE`].
    pub async fn send<P>(&self, params: &P) -> Result<P::Response, Error>
    where
        P: EchoRequest + Message,
        P::Response: Message + Default,
    {
        self.request(destination::<P>()?, params).await
    }

    /// Calls [`EchoRequest::METHOD`] on an explicit service or URL using binary Protobuf.
    /// The request's retry and timeout settings apply unless overridden on the requester.
    pub async fn request<P>(&self, service: &str, params: &P) -> Result<P::Response, Error>
    where
        P: EchoRequest + Message,
        P::Response: Message + Default,
    {
        self.with_defaults(P::RETRIES, P::TIMEOUT).call(service, P::METHOD, params).await
    }

    /// Calls a method by name using binary Protobuf, without an [`EchoRequest`] implementation.
    pub async fn call<T: Message + Default>(&self, service: &str, method: &str, params: &impl Message) -> Result<T, Error> {
        let envelope = ProtoRequest {
            method: method.to_string(),
            service: service.to_string(),
            params: params.encode_to_vec(),
            date_ms: DateTime::now().timestamp_millis(),
            signature: self.signature()?,
        };
        let bytes = self
            .post(service, protobuf::CONTENT_TYPE, Bytes::from(envelope.encode_to_vec()), protobuf_answer)
            .await
            .map_err(|failure| map_failure(service, method, failure))?;
        T::decode(bytes.as_slice())
            .map_err(|error| Error::internal(format!("Invalid protobuf answer of {service}/{method}: {error}")))
    }

    /// Explicit Protobuf alias for [`Self::send`].
    pub async fn send_protobuf<P>(&self, params: &P) -> Result<P::Response, Error>
    where
        P: EchoRequest + Message,
        P::Response: Message + Default,
    {
        self.send(params).await
    }

    /// Explicit Protobuf alias for [`Self::request`].
    pub async fn request_protobuf<P>(&self, service: &str, params: &P) -> Result<P::Response, Error>
    where
        P: EchoRequest + Message,
        P::Response: Message + Default,
    {
        self.request(service, params).await
    }

    /// Sends an Orionjs-compatible JSON request to [`EchoRequest::SERVICE`].
    pub async fn send_json<P>(&self, params: &P) -> Result<P::Response, Error>
    where
        P: EchoRequest + Serialize,
        P::Response: DeserializeOwned,
    {
        self.request_json(destination::<P>()?, params).await
    }

    /// Calls [`EchoRequest::METHOD`] on an explicit service or URL using JSON.
    pub async fn request_json<P>(&self, service: &str, params: &P) -> Result<P::Response, Error>
    where
        P: EchoRequest + Serialize,
        P::Response: DeserializeOwned,
    {
        self.with_defaults(P::RETRIES, P::TIMEOUT).call_json(service, P::METHOD, params).await
    }

    fn with_defaults(&self, retries: Option<u32>, timeout: Option<Duration>) -> Self {
        Self {
            shared: self.shared.clone(),
            retries: self.retries.or(retries),
            timeout: self.timeout.or(timeout),
        }
    }

    /// Calls a method by name using Orionjs-compatible JSON, without an [`EchoRequest`] implementation.
    pub async fn call_json<T: DeserializeOwned>(&self, service: &str, method: &str, params: impl Serialize) -> Result<T, Error> {
        let result = self.call_bson(service, method, params).await?;
        decode(result).map_err(|error| Error::internal(format!("Invalid answer of {service}/{method}: {error}")))
    }

    /// [`Requester::call_json`] with the answer as it came, without decoding it: `undefined` stays
    /// `Bson::Undefined`. Cheaper than `call_json::<Bson>`, which builds the value again, for a
    /// service that passes the answer on.
    pub async fn call_bson(&self, service: &str, method: &str, params: impl Serialize) -> Result<Bson, Error> {
        let params = js::to_js_string(&params)
            .map_err(|error| Error::internal(format!("Unable to serialize the params of {method}: {error}")))?;
        let body = json!({
            "body": {
                "method": method,
                "service": service,
                "serializedParams": params,
                "date": js::to_iso_string(DateTime::now().timestamp_millis()),
            },
            "signature": self.signature()?,
        });
        self.post(service, "application/json", Bytes::from(body.to_string()), json_answer)
            .await
            .map_err(|failure| map_failure(service, method, failure))
    }

    // Decode the outer envelope on every attempt. Errors returned by the service and
    // failures decoding the application payload never cause another request.
    async fn post<T>(
        &self,
        service: &str,
        content_type: &'static str,
        body: Bytes,
        decode: Decoder<T>,
    ) -> Result<T, Failure> {
        let url = self.shared.settings.read().unwrap_or_else(PoisonError::into_inner).url(service);
        let url = url.map_err(|error| Failure::Network(error.message()))?;
        let http = self.http().map_err(|error| Failure::Network(error.message()))?;
        let mut retries = self.retries.unwrap_or(0);
        loop {
            match self.post_once(&http, &url, content_type, &body, decode).await {
                Err(Failure::Retryable(_)) if retries > 0 => {
                    retries -= 1;
                    tokio::time::sleep(RETRY_DELAY).await;
                }
                result => return result,
            }
        }
    }

    /// One attempt, following redirects with the same body like the JS client.
    async fn post_once<T>(
        &self,
        http: &HttpClient,
        url: &str,
        content_type: &'static str,
        body: &Bytes,
        decode: Decoder<T>,
    ) -> Result<T, Failure> {
        let mut target: Uri = url.parse().map_err(|_| Failure::Retryable(format!("Invalid URL: {url}")))?;
        for _ in 0..=MAX_REDIRECTS {
            match self.exchange(http, &target, content_type, body.clone(), decode).await? {
                Hop::Answer(answer) => return Ok(answer),
                Hop::Redirect(location) => target = redirect_uri(&target, &location).map_err(Failure::Retryable)?,
            }
        }
        Err(Failure::Retryable("Echoes request exceeded the redirect limit".to_string()))
    }

    async fn exchange<T>(
        &self,
        http: &HttpClient,
        uri: &Uri,
        content_type: &'static str,
        body: Bytes,
        decode: Decoder<T>,
    ) -> Result<Hop<T>, Failure> {
        let exchange = async {
            let request = Request::post(uri.clone())
                .header(USER_AGENT, "Orionjs-Echoes/1.1")
                .header(CONTENT_TYPE, content_type)
                .body(Full::new(body))
                .map_err(|error| Failure::Retryable(error.to_string()))?;
            let response = http.request(request).await.map_err(|error| Failure::Retryable(describe(&error)))?;
            let status = response.status();
            if status.is_redirection()
                && let Some(location) = response.headers().get(LOCATION)
            {
                return Ok(Hop::Redirect(String::from_utf8_lossy(location.as_bytes()).into_owned()));
            }
            let (parts, body) = response.into_parts();
            let bytes = body.collect().await.map_err(|error| Failure::Retryable(describe(&error)))?.to_bytes();
            if !status.is_success() {
                return Err(Failure::Retryable(format!("Request failed with status code {}", status.as_u16())));
            }
            let content_type = parts.headers.get(CONTENT_TYPE).and_then(|value| value.to_str().ok());
            decode(status.as_u16(), content_type, &bytes).map(Hop::Answer)
        };
        let Some(timeout) = self.timeout else { return exchange.await };
        tokio::time::timeout(timeout, exchange)
            .await
            .unwrap_or_else(|_| Err(Failure::Retryable(format!("Echoes request timed out after {}ms", timeout.as_millis()))))
    }
}

fn json_answer(status: u16, _: Option<&str>, bytes: &[u8]) -> Result<Bson, Failure> {
    let data = if bytes.is_empty() {
        json!({})
    } else {
        serde_json::from_slice::<Value>(bytes).map_err(|error| Failure::Retryable(error.to_string()))?
    };
    if status != 200 {
        return Err(Failure::Network(format!("Wrong status code {status}")));
    }
    if is_truthy(data.get("error")) {
        return Err(Failure::Remote(remote_error(&data)));
    }
    let parsed = match data.get("result") {
        None => Ok(Bson::Undefined),
        Some(Value::String(serialized)) => js::parse(serialized).map_err(drop),
        Some(value @ (Value::Null | Value::Bool(_) | Value::Number(_))) => js::parse(&value.to_string()).map_err(drop),
        Some(_) => Err(()),
    };
    parsed.map_err(|()| Failure::Network("Error deserializing echo message".to_string()))
}

fn protobuf_answer(status: u16, content_type: Option<&str>, bytes: &[u8]) -> Result<Vec<u8>, Failure> {
    if status != 200 {
        return Err(Failure::Network(format!("Wrong status code {status}")));
    }
    if content_type.is_some_and(protobuf::is_json_content_type) {
        if let Ok(data) = serde_json::from_slice::<Value>(bytes)
            && is_truthy(data.get("error"))
        {
            return Err(Failure::Remote(remote_error(&data)));
        }
        return Err(Failure::Network(
            "Expected protobuf response from echoes service, got JSON".to_string(),
        ));
    }
    if !content_type.is_some_and(protobuf::is_protobuf_content_type) {
        let content_type = content_type.unwrap_or("missing");
        return Err(Failure::Network(format!(
            "Unexpected Content-Type in echoes protobuf response: {content_type}"
        )));
    }
    let response = ProtoResponse::decode(bytes)
        .map_err(|_| Failure::Retryable("Error deserializing protobuf echo message".to_string()))?;
    match response.payload {
        Some(ProtoPayload::Result(result)) => Ok(result),
        Some(ProtoPayload::Error(error)) => Err(Failure::Remote(proto_remote_error(&error))),
        None => Err(Failure::Retryable("Error deserializing protobuf echo message".to_string())),
    }
}

fn map_failure(service: &str, method: &str, failure: Failure) -> Error {
    match failure {
        Failure::Retryable(message) | Failure::Network(message) => {
            Error::Internal(format!("Echoes request network error calling {service}/{method}: {message}"))
        }
        Failure::Remote(Error::Internal(message)) => {
            Error::Internal(format!("Echoes request error calling {service}/{method}: {message}"))
        }
        Failure::Remote(error) => error,
    }
}

/// The process's provider if it installed one, otherwise ring, which the MongoDB driver
/// already uses (aws-lc-rs, rustls' default, needs a C toolchain to build).
#[expect(deprecated, reason = "ring's provider is deprecated only for lacking post-quantum key exchange")]
fn crypto_provider() -> Arc<rustls::crypto::CryptoProvider> {
    rustls::crypto::CryptoProvider::get_default()
        .cloned()
        .unwrap_or_else(|| Arc::new(rustls::crypto::ring::default_provider()))
}

/// The error and its causes: hyper's own message alone is just `client error (Connect)`.
fn describe(error: &(dyn std::error::Error + 'static)) -> String {
    let mut message = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        message.push_str(": ");
        message.push_str(&cause.to_string());
        source = cause.source();
    }
    message
}

/// `new URL(location, url)` for the locations servers send: absolute, scheme-relative,
/// absolute-path and relative-path.
pub(crate) fn redirect_uri(base: &Uri, location: &str) -> Result<Uri, String> {
    let scheme = base.scheme_str().unwrap_or("http");
    let authority = base.authority().map_or("", |authority| authority.as_str());
    let url = if location.starts_with("http://") || location.starts_with("https://") {
        location.to_string()
    } else if location.starts_with("//") {
        format!("{scheme}:{location}")
    } else if location.starts_with('/') {
        format!("{scheme}://{authority}{location}")
    } else {
        let path = base.path();
        let directory = &path[..path.rfind('/').map_or(0, |index| index + 1)];
        format!("{scheme}://{authority}{directory}{location}")
    };
    url.parse().map_err(|_| format!("Invalid redirect location: {location}"))
}

/// JS truthiness of a JSON value.
fn is_truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null | Value::Bool(false)) => false,
        Some(Value::String(text)) => !text.is_empty(),
        Some(Value::Number(number)) => number.as_f64().is_some_and(|number| number != 0.0),
        Some(_) => true,
    }
}

/// `${value}` of a JSON string, or the JSON of anything else.
fn text(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(text)) => text.clone(),
        Some(value) => value.to_string(),
    }
}

fn entries(value: Option<&Value>) -> Vec<(String, String)> {
    let Some(Value::Object(object)) = value else { return Vec::new() };
    object.iter().map(|(key, value)| (key.clone(), text(Some(value)))).collect()
}

/// Validation errors keep what the service sent: a code, or another value a JS validator
/// returned.
fn codes(value: Option<&Value>) -> Vec<(String, ValidationCode)> {
    let Some(Value::Object(object)) = value else { return Vec::new() };
    object
        .iter()
        .map(|(key, value)| {
            let code = match value {
                Value::String(code) => ValidationCode::new(code.clone()),
                value => ValidationCode::with_value(text(Some(value)), value.clone()),
            };
            (key.clone(), code)
        })
        .collect()
}

/// The JS client rethrows `UserError` and `ValidationError` answers (with their info) and turns
/// every other error into a plain `Error` with its message.
fn remote_error(data: &Value) -> Error {
    let info = data.get("errorInfo").filter(|info| is_truthy(Some(info)));
    if let Some(info) = info
        && let Some(error) = structured_remote_error(
            info,
            is_truthy(data.get("isValidationError")),
            is_truthy(data.get("isUserError")),
        )
    {
        return error;
    }
    Error::Internal(text(data.get("error")))
}

fn proto_remote_error(error: &ProtoError) -> Error {
    if !error.error_info_json.is_empty()
        && let Ok(info) = serde_json::from_str::<Value>(&error.error_info_json)
        && is_truthy(Some(&info))
        && let Some(structured) = structured_remote_error(&info, error.is_validation_error, error.is_user_error)
    {
        return structured;
    }
    Error::Internal(error.message.clone())
}

fn structured_remote_error(info: &Value, is_validation_error: bool, is_user_error: bool) -> Option<Error> {
    if is_validation_error {
        return Some(Error::validation_with_labels(
            codes(info.get("validationErrors")),
            entries(info.get("labels")),
        ));
    }
    if is_user_error {
        let (code, message) = (text(info.get("error")), text(info.get("message")));
        // `new UserError(message)`: a user error without a message has the code `error`.
        let (code, message) =
            if message.is_empty() && !code.is_empty() { ("error".to_string(), code) } else { (code, message) };
        return Some(Error::User { code, message, extra: info.get("extra").cloned() });
    }
    None
}

/// Like params: an `undefined` answer, field or item is `Bson::Undefined` in a `Bson` or a
/// `Document`, and `null` (`None`) in everything else.
fn decode<T: DeserializeOwned>(value: Bson) -> Result<T, bson::de::Error> {
    crate::js::from_js_bson(value)
}
