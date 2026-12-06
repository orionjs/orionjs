use std::sync::Arc;

use axum::extract::{FromRequestParts, OptionalFromRequestParts};
use axum::http::HeaderMap;
use axum::http::header::AUTHORIZATION;
use axum::http::request::Parts;
use jsonwebtoken::{Algorithm, DecodingKey, Validation, decode, decode_header};
use serde::de::DeserializeOwned;

use crate::Error;

/// How tokens are read and verified. Set it with [`crate::App::jwt`].
///
/// By default the token comes in `Authorization: Bearer <token>`; [`JwtConfig::header`] reads
/// it from another header. A config can have several keys, for tokens of different issuers:
/// each token is verified with the keys whose `Validation` accepts its algorithm, in order, and
/// the first one that verifies it wins.
///
/// ```no_run
/// use orionrs::JwtConfig;
/// use orionrs::jsonwebtoken::{Algorithm, DecodingKey, Validation};
///
/// # fn run(echoes_password: &str, public_key: &[u8]) -> Result<(), orionrs::jsonwebtoken::errors::Error> {
/// let sessions = Validation::new(Algorithm::RS256);
/// let config = JwtConfig::hs256(echoes_password)
///     .key(DecodingKey::from_rsa_pem(public_key)?, sessions)
///     .header("x-orion-jwt");
/// # Ok(()) }
/// ```
#[derive(Clone)]
pub struct JwtConfig {
    keys: Vec<Arc<JwtKey>>,
    header: Option<String>,
}

struct JwtKey {
    /// A key that can't be built (an empty HMAC secret) rejects every token.
    key: Result<DecodingKey, String>,
    validation: Validation,
    /// Put before the messages of the tokens this key refuses (`JWT Session Error: `).
    error_prefix: String,
    /// Logs the key's error the first time a token reaches it, once logging is set up.
    logged: std::sync::Once,
}

impl std::fmt::Debug for JwtConfig {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("JwtConfig").field("header", &self.header).finish_non_exhaustive()
    }
}

impl JwtConfig {
    /// HMAC-SHA256 with a shared secret.
    pub fn hs256(secret: impl AsRef<[u8]>) -> Self {
        Self::from_key(hs256_key(secret.as_ref()), Validation::new(Algorithm::HS256))
    }

    /// Any key and validation rules (RS256, issuer, audience...).
    pub fn new(key: DecodingKey, validation: Validation) -> Self {
        Self::from_key(Ok(key), validation)
    }

    fn from_key(key: Result<DecodingKey, String>, validation: Validation) -> Self {
        Self { keys: vec![Arc::new(JwtKey::new(key, validation))], header: None }
    }

    /// Another key, tried after the previous ones for the algorithms its `validation` accepts.
    pub fn key(mut self, key: DecodingKey, validation: Validation) -> Self {
        self.keys.push(Arc::new(JwtKey::new(Ok(key), validation)));
        self
    }

    /// Put before the 401 message of tokens the last key added refuses, as some apps do for
    /// one kind of token: `.error_prefix("JWT Session Error: ")` answers
    /// `JWT Session Error: jwt expired`.
    pub fn error_prefix(mut self, prefix: impl Into<String>) -> Self {
        if let Some(key) = self.keys.pop() {
            let key = Arc::try_unwrap(key).unwrap_or_else(|key| JwtKey::new(key.key.clone(), key.validation.clone()));
            self.keys.push(Arc::new(JwtKey { error_prefix: prefix.into(), ..key }));
        }
        self
    }

    /// Reads the token from this header (`x-orion-jwt`, for example) instead of
    /// `Authorization`. A `Bearer ` prefix is optional there.
    pub fn header(mut self, name: impl Into<String>) -> Self {
        self.header = Some(name.into().to_ascii_lowercase());
        self
    }

    /// `jwt_secret` / `JWT_SECRET` from the env file, HS256.
    pub fn from_env(env: &orionrs_env::Env) -> Option<Self> {
        env.get("jwt_secret", "JWT_SECRET").map(Self::hs256)
    }

    /// The token of a request, if it has one.
    fn get_token<'a>(&self, headers: &'a HeaderMap) -> Option<&'a str> {
        let value = match &self.header {
            Some(name) => headers.get(name.as_str()),
            None => headers.get(AUTHORIZATION),
        }?;
        let value = value.to_str().ok()?.trim();
        let token = match &self.header {
            Some(_) => strip_bearer(value).unwrap_or(value),
            None => strip_bearer(value)?,
        };
        (!token.is_empty()).then_some(token)
    }

    /// The verified claims of a request's token: `None` without a token, and an `Error::Auth`
    /// (401) when it doesn't verify. What the [`Jwt`] extractor does, for middleware.
    pub fn verify<C: DeserializeOwned>(&self, headers: &HeaderMap) -> Result<Option<C>, Error> {
        self.get_token(headers).map(|token| self.decode(token)).transpose()
    }

    /// The verified claims of a token.
    pub fn decode<C: DeserializeOwned>(&self, token: &str) -> Result<C, Error> {
        // A token no key gets to check takes the prefix of the last key, the one Node apps with a
        // prefix verify with.
        let prefix = self.keys.last().map_or("", |key| key.error_prefix.as_str());
        let algorithm = decode_header(token).map_err(|error| invalid_token(&error, prefix))?.alg;
        let mut last_error = None;
        let mut invalid_key = None;
        for key in self.keys.iter().filter(|key| key.validation.algorithms.contains(&algorithm)) {
            let decoding_key = match &key.key {
                Ok(decoding_key) => decoding_key,
                Err(error) => {
                    // A precheck on the event's metadata (level, target and fields), so a check before
                    // logging is set up, or while an `EnvFilter` drops it, doesn't use up the log. A
                    // filter on the exact callsite or on the event itself may still use it up.
                    if tracing::event_enabled!(tracing::Level::ERROR, error, message) {
                        key.logged.call_once(|| tracing::error!(error, "A JWT key can't be used: it refuses every token"));
                    }
                    invalid_key = Some(error);
                    continue;
                }
            };
            match decode::<C>(token, decoding_key, &key.validation) {
                Ok(data) => return Ok(data.claims),
                Err(error) => last_error = Some((error, key.error_prefix.as_str())),
            }
        }
        match (last_error, invalid_key) {
            (Some((error, prefix)), _) => Err(invalid_token(&error, prefix)),
            (None, Some(error)) => Err(Error::internal(format!("Invalid JWT key: {error}"))),
            (None, None) => Err(Error::auth(format!("{prefix}invalid algorithm"))),
        }
    }
}

impl JwtKey {
    fn new(key: Result<DecodingKey, String>, validation: Validation) -> Self {
        Self { key, validation, error_prefix: String::new(), logged: std::sync::Once::new() }
    }
}

/// An empty secret would verify tokens signed with an empty secret.
fn hs256_key(secret: &[u8]) -> Result<DecodingKey, String> {
    if secret.is_empty() {
        return Err("the HMAC secret is empty".into());
    }
    Ok(DecodingKey::from_secret(secret))
}

/// A 401 with the message of the Node `jsonwebtoken` package, which clients may look for
/// (`jwt expired`).
fn invalid_token(error: &jsonwebtoken::errors::Error, prefix: &str) -> Error {
    use jsonwebtoken::errors::ErrorKind;
    let message = match error.kind() {
        ErrorKind::ExpiredSignature => "jwt expired",
        ErrorKind::ImmatureSignature => "jwt not active",
        ErrorKind::InvalidSignature => "invalid signature",
        ErrorKind::InvalidAlgorithm | ErrorKind::MissingAlgorithm => "invalid algorithm",
        ErrorKind::InvalidIssuer => "jwt issuer invalid",
        ErrorKind::InvalidAudience => "jwt audience invalid",
        ErrorKind::InvalidSubject => "jwt subject invalid",
        _ => "jwt malformed",
    };
    Error::auth(format!("{prefix}{message}"))
}

fn strip_bearer(value: &str) -> Option<&str> {
    value.strip_prefix("Bearer ").or_else(|| value.strip_prefix("bearer "))
}

/// The verified claims of the request's token (`Authorization: Bearer <token>`, or the header
/// set with [`JwtConfig::header`]).
///
/// `Jwt<Claims>` rejects the request with 401 when the token is missing or invalid;
/// `Option<Jwt<Claims>>` is `None` without a token and still rejects an invalid one.
#[derive(Debug)]
pub struct Jwt<C>(pub C);

/// The claims, or `None` without a token. Without a config only a missing token is valid.
fn verify<C: DeserializeOwned>(parts: &Parts) -> Result<Option<C>, Error> {
    match parts.extensions.get::<JwtConfig>() {
        Some(config) => config.verify(&parts.headers),
        None if parts.headers.contains_key(AUTHORIZATION) => {
            Err(Error::internal("Jwt extractor used without App::jwt(...)"))
        }
        None => Ok(None),
    }
}

impl<C: DeserializeOwned, S: Send + Sync> FromRequestParts<S> for Jwt<C> {
    type Rejection = Error;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Error> {
        verify(parts)?.map(Jwt).ok_or_else(|| Error::auth("Missing token"))
    }
}

impl<C: DeserializeOwned, S: Send + Sync> OptionalFromRequestParts<S> for Jwt<C> {
    type Rejection = Error;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Option<Self>, Error> {
        Ok(verify(parts)?.map(Jwt))
    }
}

#[cfg(test)]
mod tests {
    use axum::http::{HeaderMap, HeaderValue};
    use jsonwebtoken::{Algorithm, DecodingKey, EncodingKey, Header, Validation, encode};
    use serde::{Deserialize, Serialize};

    use super::JwtConfig;
    use crate::Error;

    #[derive(Serialize, Deserialize, Debug, PartialEq)]
    struct Claims {
        sub: String,
        exp: u64,
        iss: Option<String>,
    }

    fn claims(issuer: Option<&str>) -> Claims {
        Claims { sub: "user-1".into(), exp: 4_102_444_800, iss: issuer.map(Into::into) }
    }

    fn hs256(secret: &str, claims: &Claims) -> String {
        encode(&Header::new(Algorithm::HS256), claims, &EncodingKey::from_secret(secret.as_bytes()))
            .unwrap()
    }

    fn headers(name: &str, value: &str) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(axum::http::HeaderName::from_bytes(name.as_bytes()).unwrap(), HeaderValue::from_str(value).unwrap());
        headers
    }

    #[test]
    fn reads_bearer_tokens_or_another_header() {
        let token = hs256("secret", &claims(None));
        let config = JwtConfig::hs256("secret");
        let bearer = headers("authorization", &format!("Bearer {token}"));
        assert_eq!(config.verify::<Claims>(&bearer).unwrap(), Some(claims(None)));
        assert_eq!(config.verify::<Claims>(&headers("authorization", &token)).unwrap(), None);

        let config = config.header("X-Orion-JWT");
        assert_eq!(config.verify::<Claims>(&headers("x-orion-jwt", &token)).unwrap(), Some(claims(None)));
        assert_eq!(config.verify::<Claims>(&bearer).unwrap(), None);
    }

    #[test]
    fn tries_each_key_of_the_token_algorithm() {
        let mut services = Validation::new(Algorithm::HS256);
        services.set_issuer(&["services"]);
        let config = JwtConfig::hs256("sessions").key(DecodingKey::from_secret(b"services"), services);

        let session = hs256("sessions", &claims(None));
        let service = hs256("services", &claims(Some("services")));
        assert_eq!(config.decode::<Claims>(&session).unwrap(), claims(None));
        assert_eq!(config.decode::<Claims>(&service).unwrap(), claims(Some("services")));

        let forged = hs256("other", &claims(Some("services")));
        assert!(matches!(config.decode::<Claims>(&forged), Err(Error::Auth(message)) if message == "invalid signature"));
        let rs256 = JwtConfig::new(DecodingKey::from_secret(b"x"), Validation::new(Algorithm::RS256));
        assert!(matches!(rs256.decode::<Claims>(&session), Err(Error::Auth(message)) if message == "invalid algorithm"));
    }

    /// A 1024-bit key, like the local keys of some Orionjs apps. jsonwebtoken with `ring`
    /// rejected these as `InvalidSignature`, and jsonwebtoken 12 (`rsa` 0.10) rejects 1023-bit
    /// ones.
    const RSA_1024_PUBLIC_KEY: &str = "-----BEGIN PUBLIC KEY-----\nMIGfMA0GCSqGSIb3DQEBAQUAA4GNADCBiQKBgQDFBCwHGXIVizn6tJWD3KyvhK4C\nijxOMj0/emGGIONGVeBk9U1eZltItfF0YhDopYaxrYHhBrErngHr5wj/DomQI6WL\n9vsjQqfx+6Rv9wyGuwwtHTgHMoOPZ998HniujmbMv0UOYQZiUcBVr6r+zzXj0+XX\njti8EZGVBCDmfgxhuwIDAQAB\n-----END PUBLIC KEY-----";
    const RSA_1024_TOKEN: &str = "eyJhbGciOiJSUzI1NiIsInR5cCI6IkpXVCJ9.eyJzdWIiOiJ1c2VyLTEiLCJleHAiOjQxMDI0NDQ4MDB9.v6eEDw-nEZEJ35KoRlIG1joBpI4TbGqTfpcTyut_n-9GQRGnRlvAairCzobwIsisjVv1Ty8HD32via6Kb5sSxvvaAWVRYxwVn1ZuGgDWSvgsJs2im6j4pq_iulrIuUGa0oNeH0ymSTa8mnO_-F301w-laMnWvhevgskxMIkyW48";

    const RSA_1023_PUBLIC_KEY: &str = "-----BEGIN PUBLIC KEY-----\nMIGeMA0GCSqGSIb3DQEBAQUAA4GMADCBiAKBgHoRcm9YiQNY54OCJ5OYpptpHw/C\ndqU+ZJCX6LHAtDP0xBh3MCSIyw4/ws+shJ3IlW8Sxg8LM5+fFku7ViQkQk5PMTN+\nAQX3+4AcOCAi79cp2xJGIcqeqgtFw+g6JEZVY6GbOLyzORHmt9o5mGqmJ2PiZxF/\n4BaByuHnLBAtvgeDAgMBAAE=\n-----END PUBLIC KEY-----";
    const RSA_1023_TOKEN: &str = "eyJhbGciOiJSUzI1NiIsInR5cCI6IkpXVCJ9.eyJzdWIiOiJ1c2VyLTEiLCJleHAiOjQxMDI0NDQ4MDB9.Wj-p8wS4TVnUglYvow89CIwGvjvHnir9u0mWqfR7oidwo29bYWtL9ccQfOrft2FlGObNHwS2JumzaEOQ-8mBtGG_nk-qw1vD9W7OVOltbMKlIdbL_TdccQA1Frb26c3ivlVstbLKlfB2ns4Kxm2VwFhQEkN8JupTgd135t4jwwY";

    #[derive(Deserialize, Debug, PartialEq)]
    struct Subject {
        sub: String,
    }

    #[test]
    fn verifies_tokens_of_small_rsa_keys() {
        for (public_key, token) in [(RSA_1024_PUBLIC_KEY, RSA_1024_TOKEN), (RSA_1023_PUBLIC_KEY, RSA_1023_TOKEN)] {
            let key = DecodingKey::from_rsa_pem(public_key.as_bytes()).unwrap();
            let config = JwtConfig::new(key, Validation::new(Algorithm::RS256));
            assert_eq!(config.decode::<Subject>(token).unwrap(), Subject { sub: "user-1".into() });
        }
    }

    #[test]
    fn answers_with_the_messages_of_node_jsonwebtoken() {
        let expired = Claims { sub: "user-1".into(), exp: 1, iss: None };
        let config = JwtConfig::hs256("secret");
        assert!(matches!(config.decode::<Claims>(&hs256("secret", &expired)), Err(Error::Auth(message)) if message == "jwt expired"));
        assert!(matches!(config.decode::<Claims>("nope"), Err(Error::Auth(message)) if message == "jwt malformed"));
        let sessions = config.error_prefix("JWT Session Error: ");
        assert!(matches!(sessions.decode::<Claims>(&hs256("secret", &expired)), Err(Error::Auth(message)) if message == "JWT Session Error: jwt expired"));
        assert!(matches!(sessions.decode::<Claims>("garbage"), Err(Error::Auth(message)) if message == "JWT Session Error: jwt malformed"));
    }

    /// Counts the events it receives.
    struct Count(std::sync::Arc<std::sync::atomic::AtomicUsize>);

    impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for Count {
        fn on_event(&self, _event: &tracing::Event<'_>, _context: tracing_subscriber::layer::Context<'_, S>) {
            self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
    }

    #[test]
    fn logs_an_unusable_key_once_logging_is_set_up() {
        use tracing_subscriber::layer::SubscriberExt as _;
        let token = hs256("secret", &claims(None));
        let config = JwtConfig::hs256("");
        let _ = config.decode::<Claims>(&token);

        let events = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let subscriber = |filter: &str| {
            let filter = tracing_subscriber::EnvFilter::new(filter);
            tracing_subscriber::registry().with(filter).with(Count(events.clone()))
        };
        tracing::subscriber::with_default(subscriber("off"), || config.decode::<Claims>(&token)).ok();
        tracing::subscriber::with_default(subscriber("[{error}]=error"), || {
            let _ = config.decode::<Claims>(&token);
            let _ = config.decode::<Claims>(&token);
        });
        assert_eq!(events.load(std::sync::atomic::Ordering::SeqCst), 1);
    }

    #[test]
    fn rejects_every_token_with_an_empty_secret() {
        let token = hs256("secret", &claims(None));
        assert!(matches!(JwtConfig::hs256("").decode::<Claims>(&token), Err(Error::Internal(_))));
        let config = JwtConfig::hs256("").key(DecodingKey::from_secret(b"secret"), Validation::new(Algorithm::HS256));
        assert_eq!(config.decode::<Claims>(&token).unwrap(), claims(None));
    }
}
