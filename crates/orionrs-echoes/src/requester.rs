//! The echoes request client (`request()` in JS): same body, signature, retries and errors, so
//! the service called can't tell a Rust caller from a JS one.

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
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::dns::CachedResolver;
use crate::echo::EchoRequest;
use crate::js;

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
/// use serde::{Deserialize, Serialize};
///
/// #[derive(Serialize)]
/// #[serde(rename_all = "camelCase")]
/// struct GetUser { user_id: String }
///
/// #[derive(Deserialize)]
/// struct User { name: String }
///
/// impl EchoRequest for GetUser {
///     const METHOD: &'static str = "getUser";
///     type Response = User;
/// }
///
/// let echoes = Echoes::new().service("users", "http://users:3000/echoes-services");
/// let requester = echoes.requester();
///
/// let user = requester.request("users", &GetUser { user_id: "1".into() }).await?;
/// let count: u64 = requester
///     .retries(2)
///     .timeout(Duration::from_secs(5))
///     .call("users", "countUsers", serde_json::json!({"active": true}))
///     .await?;
/// # let _ = (user.name, count);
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

enum Hop {
    Redirect(String),
    Answer(u16, Value),
}

/// Why a call failed: it got no answer, or the service answered an error.
enum Failure {
    Network(String),
    Remote(Error),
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

    /// Calls the method of `P` ([`EchoRequest::METHOD`]) on [`EchoRequest::SERVICE`], with the
    /// request's retries and timeout, and decodes its answer as `P::Response`.
    pub async fn send<P>(&self, params: &P) -> Result<P::Response, Error>
    where
        P: EchoRequest + Serialize,
        P::Response: DeserializeOwned,
    {
        let Some(service) = P::SERVICE else {
            return Err(Error::internal(format!("Echo request {} has no service (EchoRequest::SERVICE)", P::METHOD)));
        };
        self.request(service, params).await
    }

    /// Calls the method of `P` ([`EchoRequest::METHOD`]) on `service`, a name from
    /// [`crate::Echoes::service`] or a URL, and decodes its answer as `P::Response`. The
    /// request's retries and timeout apply unless this requester set its own.
    pub async fn request<P>(&self, service: &str, params: &P) -> Result<P::Response, Error>
    where
        P: EchoRequest + Serialize,
        P::Response: DeserializeOwned,
    {
        let requester = Self {
            shared: self.shared.clone(),
            retries: self.retries.or(P::RETRIES),
            timeout: self.timeout.or(P::TIMEOUT),
        };
        requester.call(service, P::METHOD, params).await
    }

    /// Calls `method` on `service` without an [`EchoRequest`] type: `request({service, method,
    /// params})` in JS.
    pub async fn call<T: DeserializeOwned>(&self, service: &str, method: &str, params: impl Serialize) -> Result<T, Error> {
        let result = self.call_bson(service, method, params).await?;
        decode(result).map_err(|error| Error::internal(format!("Invalid answer of {service}/{method}: {error}")))
    }

    /// [`Requester::call`] with the answer as it came, without decoding it: `undefined` stays
    /// `Bson::Undefined`. Cheaper than `call::<Bson>`, which builds the value again, for a
    /// service that passes the answer on.
    pub async fn call_bson(&self, service: &str, method: &str, params: impl Serialize) -> Result<Bson, Error> {
        let params = bson::to_bson(&params)
            .map_err(|error| Error::internal(format!("Unable to serialize the params of {method}: {error}")))?;
        let body = json!({
            "body": {
                "method": method,
                "service": service,
                "serializedParams": js::serialize(&params),
                "date": js::to_iso_string(DateTime::now().timestamp_millis()),
            },
            "signature": self.signature()?,
        });
        self.answer(service, &body).await.map_err(|failure| match failure {
            Failure::Network(message) => Error::Internal(format!("Echoes request network error calling {service}/{method}: {message}")),
            Failure::Remote(Error::Internal(message)) => Error::Internal(format!("Echoes request error calling {service}/{method}: {message}")),
            Failure::Remote(error) => error,
        })
    }

    /// The result, or why there is none. `call` adds the JS prefixes.
    async fn answer(&self, service: &str, body: &Value) -> Result<Bson, Failure> {
        let url = self.shared.settings.read().unwrap_or_else(PoisonError::into_inner).url(service);
        let url = url.map_err(|error| Failure::Network(error.message()))?;
        let http = self.http().map_err(|error| Failure::Network(error.message()))?;
        let (status, data) = self.post(&http, &url, body).await.map_err(Failure::Network)?;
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

    async fn post(&self, http: &HttpClient, url: &str, body: &Value) -> Result<(u16, Value), String> {
        let body = Bytes::from(body.to_string());
        let mut retries = self.retries.unwrap_or(0);
        loop {
            match self.post_once(http, url, &body).await {
                Err(_) if retries > 0 => {
                    retries -= 1;
                    tokio::time::sleep(RETRY_DELAY).await;
                }
                result => return result,
            }
        }
    }

    /// One attempt, following redirects with the same body like the JS client.
    async fn post_once(&self, http: &HttpClient, url: &str, body: &Bytes) -> Result<(u16, Value), String> {
        let mut target: Uri = url.parse().map_err(|_| format!("Invalid URL: {url}"))?;
        for _ in 0..=MAX_REDIRECTS {
            match self.exchange(http, &target, body.clone()).await? {
                Hop::Answer(status, data) => return Ok((status, data)),
                Hop::Redirect(location) => target = redirect_uri(&target, &location)?,
            }
        }
        Err("Echoes request exceeded the redirect limit".to_string())
    }

    async fn exchange(&self, http: &HttpClient, uri: &Uri, body: Bytes) -> Result<Hop, String> {
        let exchange = async {
            let request = Request::post(uri.clone())
                .header(USER_AGENT, "Orionjs-Echoes/1.1")
                .header(CONTENT_TYPE, "application/json")
                .body(Full::new(body))
                .map_err(|error| error.to_string())?;
            let response = http.request(request).await.map_err(|error| describe(&error))?;
            let status = response.status();
            if status.is_redirection()
                && let Some(location) = response.headers().get(LOCATION)
            {
                return Ok(Hop::Redirect(String::from_utf8_lossy(location.as_bytes()).into_owned()));
            }
            let bytes = response.into_body().collect().await.map_err(|error| describe(&error))?.to_bytes();
            if !status.is_success() {
                return Err(format!("Request failed with status code {}", status.as_u16()));
            }
            let data = if bytes.is_empty() {
                json!({})
            } else {
                serde_json::from_slice(&bytes).map_err(|error| error.to_string())?
            };
            Ok(Hop::Answer(status.as_u16(), data))
        };
        let Some(timeout) = self.timeout else { return exchange.await };
        tokio::time::timeout(timeout, exchange)
            .await
            .unwrap_or_else(|_| Err(format!("Echoes request timed out after {}ms", timeout.as_millis())))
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
    if let Some(info) = info {
        if is_truthy(data.get("isValidationError")) {
            return Error::validation_with_labels(codes(info.get("validationErrors")), entries(info.get("labels")));
        }
        if is_truthy(data.get("isUserError")) {
            let (code, message) = (text(info.get("error")), text(info.get("message")));
            // `new UserError(message)`: a user error without a message has the code `error`.
            let (code, message) = if message.is_empty() && !code.is_empty() { ("error".to_string(), code) } else { (code, message) };
            return Error::User { code, message, extra: info.get("extra").cloned() };
        }
    }
    Error::Internal(text(data.get("error")))
}

/// Like params: an `undefined` answer, field or item is `Bson::Undefined` in a `Bson` or a
/// `Document`, and `null` (`None`) in everything else.
fn decode<T: DeserializeOwned>(value: Bson) -> Result<T, bson::de::Error> {
    crate::js::from_js_bson(value)
}
