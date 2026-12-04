use serde::Serialize;
use std::fmt;

/// Errors returned by exported functions. They reach JS as Orion errors:
/// `User` becomes `UserError`, `Validation` becomes `ValidationError`.
#[derive(Debug, Clone, PartialEq)]
pub enum NativeError {
  User { code: String, message: String },
  Validation { errors: Vec<(String, String)> },
  Internal { message: String },
  PayloadTooLarge { message: String },
}

pub type Result<T, E = NativeError> = std::result::Result<T, E>;

impl NativeError {
  pub fn user(code: impl Into<String>, message: impl Into<String>) -> Self {
    Self::User { code: code.into(), message: message.into() }
  }

  pub fn validation<I, K, V>(errors: I) -> Self
  where
    I: IntoIterator<Item = (K, V)>,
    K: Into<String>,
    V: Into<String>,
  {
    let errors = errors.into_iter().map(|(k, v)| (k.into(), v.into())).collect();
    Self::Validation { errors }
  }

  pub fn internal(message: impl Into<String>) -> Self {
    Self::Internal { message: message.into() }
  }

  pub(crate) fn payload_too_large(message: impl Into<String>) -> Self {
    Self::PayloadTooLarge { message: message.into() }
  }

  pub(crate) fn to_envelope(&self) -> ErrorEnvelope<'_> {
    match self {
      Self::User { code, message } => ErrorEnvelope::new("user", Some(code), message, None),
      Self::Validation { errors } => ErrorEnvelope::new("validation", None, "Validation Error", Some(errors)),
      Self::Internal { message } => ErrorEnvelope::new("internal", None, message, None),
      Self::PayloadTooLarge { message } => {
        ErrorEnvelope::new("payloadTooLarge", Some("native/payloadTooLarge"), message, None)
      }
    }
  }
}

impl fmt::Display for NativeError {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    match self {
      Self::User { code, message } => write!(f, "{code}: {message}"),
      Self::Validation { errors } => write!(f, "validation error: {errors:?}"),
      Self::Internal { message } | Self::PayloadTooLarge { message } => f.write_str(message),
    }
  }
}

/// Lets `?` turn any standard error into an internal error.
impl<E: std::error::Error> From<E> for NativeError {
  fn from(error: E) -> Self {
    Self::internal(error.to_string())
  }
}

#[derive(Serialize)]
pub(crate) struct ErrorEnvelope<'a> {
  kind: &'static str,
  #[serde(skip_serializing_if = "Option::is_none")]
  code: Option<&'a str>,
  message: &'a str,
  #[serde(skip_serializing_if = "Option::is_none")]
  errors: Option<std::collections::BTreeMap<&'a str, &'a str>>,
}

impl<'a> ErrorEnvelope<'a> {
  fn new(
    kind: &'static str,
    code: Option<&'a str>,
    message: &'a str,
    errors: Option<&'a Vec<(String, String)>>,
  ) -> Self {
    let errors = errors.map(|list| list.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect());
    Self { kind, code, message, errors }
  }
}
