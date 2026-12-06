use std::sync::Arc;

use axum::extract::{FromRequestParts, OptionalFromRequestParts};
use axum::http::header::AUTHORIZATION;
use axum::http::request::Parts;
use jsonwebtoken::{Algorithm, DecodingKey, Validation, decode};
use serde::de::DeserializeOwned;

use crate::Error;

/// How tokens are verified. Set it with [`crate::App::jwt`].
#[derive(Clone)]
pub struct JwtConfig {
    key: Arc<DecodingKey>,
    validation: Validation,
}

impl std::fmt::Debug for JwtConfig {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("JwtConfig").finish_non_exhaustive()
    }
}

impl JwtConfig {
    /// HMAC-SHA256 with a shared secret.
    pub fn hs256(secret: impl AsRef<[u8]>) -> Self {
        Self::new(DecodingKey::from_secret(secret.as_ref()), Validation::new(Algorithm::HS256))
    }

    /// Any key and validation rules (RS256, issuer, audience...).
    pub fn new(key: DecodingKey, validation: Validation) -> Self {
        Self { key: Arc::new(key), validation }
    }

    /// `jwt_secret` / `JWT_SECRET` from the env file, HS256.
    pub fn from_env(env: &orionrs_env::Env) -> Option<Self> {
        env.get("jwt_secret", "JWT_SECRET").map(Self::hs256)
    }
}

/// The verified claims of the `Authorization: Bearer <token>` header.
///
/// `Jwt<Claims>` rejects the request with 401 when the token is missing or invalid;
/// `Option<Jwt<Claims>>` is `None` without a token and still rejects an invalid one.
#[derive(Debug)]
pub struct Jwt<C>(pub C);

fn get_token(parts: &Parts) -> Option<&str> {
    let header = parts.headers.get(AUTHORIZATION)?.to_str().ok()?;
    header.strip_prefix("Bearer ").or_else(|| header.strip_prefix("bearer "))
}

fn verify<C: DeserializeOwned>(parts: &Parts, token: &str) -> Result<C, Error> {
    let config = parts
        .extensions
        .get::<JwtConfig>()
        .ok_or_else(|| Error::internal("Jwt extractor used without App::jwt(...)"))?;
    decode::<C>(token, &config.key, &config.validation)
        .map(|data| data.claims)
        .map_err(|error| Error::auth(format!("Invalid token: {error}")))
}

impl<C: DeserializeOwned, S: Send + Sync> FromRequestParts<S> for Jwt<C> {
    type Rejection = Error;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Error> {
        let token = get_token(parts).ok_or_else(|| Error::auth("Missing token"))?;
        verify(parts, token).map(Jwt)
    }
}

impl<C: DeserializeOwned, S: Send + Sync> OptionalFromRequestParts<S> for Jwt<C> {
    type Rejection = Error;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Option<Self>, Error> {
        let Some(token) = get_token(parts) else { return Ok(None) };
        verify(parts, token).map(|claims| Some(Jwt(claims)))
    }
}
