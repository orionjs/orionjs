use std::time::Duration;

use mongodb::error::{ErrorKind, WriteFailure};

/// Errors from Pulse itself (configuration, indexes, MongoDB). Handler failures are
/// [`HandlerError`]s and are recorded on the delivery instead.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum PulseError {
    #[error("{0}")]
    Configuration(String),
    #[error("{0}")]
    Index(String),
    #[error("{0}")]
    LockLost(String),
    #[error(transparent)]
    Mongo(#[from] mongodb::error::Error),
    #[error(transparent)]
    Serialize(#[from] mongodb::bson::ser::Error),
    #[error("{0}")]
    Other(String),
}

impl PulseError {
    /// The class name the JS package uses for this error.
    pub fn name(&self) -> &'static str {
        match self {
            Self::Configuration(_) => "PulseConfigurationError",
            Self::Index(_) => "PulseIndexError",
            Self::LockLost(_) => "PulseLockLostError",
            Self::Mongo(_) => "MongoError",
            Self::Serialize(_) => "BSONError",
            Self::Other(_) => "Error",
        }
    }
}

pub type Result<T, E = PulseError> = std::result::Result<T, E>;

pub(crate) fn configuration(message: impl Into<String>) -> PulseError {
    PulseError::Configuration(message.into())
}

/// Why a handler failed. Stored on the delivery as `{code, name, message, stack}`, exactly
/// like a JS error thrown by a handler.
///
/// Any `Display` value converts into it with `?` or `.into()` (name `Error`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HandlerError {
    pub name: String,
    pub message: String,
    pub stack: Option<String>,
    not_started: Option<Duration>,
}

impl HandlerError {
    pub fn new(name: impl Into<String>, message: impl Into<String>) -> Self {
        Self { name: name.into(), message: message.into(), stack: None, not_started: None }
    }

    /// The handler didn't run (for example, what it hands events to is down). The delivery goes
    /// back to pending without using an attempt, and this process doesn't claim the topic again
    /// for `retry_after`, so another consumer of the group can take it meanwhile.
    ///
    /// It only applies to the first event of a delivery: once a handler ran, it is a normal error.
    pub fn not_started(message: impl Into<String>, retry_after: Duration) -> Self {
        Self { not_started: Some(retry_after), ..Self::new("Error", message) }
    }

    pub fn is_not_started(&self) -> bool {
        self.not_started.is_some()
    }

    pub(crate) fn retry_after(&self) -> Option<Duration> {
        self.not_started
    }

    /// The same failure, as an error of a handler that ran.
    pub(crate) fn into_started(self) -> Self {
        Self { not_started: None, ..self }
    }

    pub fn with_stack(mut self, stack: impl Into<String>) -> Self {
        self.stack = Some(stack.into());
        self
    }
}

impl<E: std::fmt::Display> From<E> for HandlerError {
    fn from(error: E) -> Self {
        Self::new("Error", error.to_string())
    }
}

/// The server error code of a write or command error.
pub(crate) fn error_code(error: &mongodb::error::Error) -> Option<i32> {
    match &*error.kind {
        ErrorKind::Command(command) => Some(command.code),
        ErrorKind::Write(WriteFailure::WriteError(write)) => Some(write.code),
        ErrorKind::Write(WriteFailure::WriteConcernError(concern)) => Some(concern.code),
        _ => None,
    }
}

pub(crate) fn is_duplicate_key(error: &mongodb::error::Error) -> bool {
    error_code(error) == Some(11000)
}
