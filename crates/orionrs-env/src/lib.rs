//! Reads the same encrypted env file as `@orion-js/env`.
//!
//! ```no_run
//! let env = orionrs_env::Env::load()?;
//! let mongo_url = env.get("mongo_url", "MONGO_URL");
//! # Ok::<(), orionrs_env::Error>(())
//! ```

mod crypto;

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use serde::Deserialize;

pub use crypto::is_post_quantum;

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    #[error("No config file found at path {0}")]
    FileNotFound(String),
    #[error("Invalid env file: {0}")]
    InvalidFile(String),
    #[error("Orion encrypted env was passed but ORION_ENV_SECRET_KEY is not defined")]
    MissingSecretKey,
    #[error("ORION_ENV_SECRET_KEY is not the right key for \"{0}\"")]
    WrongKey(String),
    #[error("The secret key is not a valid orion-env key")]
    InvalidKey,
    #[error("The value and the secret key use different encryption schemes (post-quantum vs legacy)")]
    SchemeMismatch,
    #[error("Could not decrypt message")]
    Decrypt,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Config {
    #[serde(default)]
    clean_keys: BTreeMap<String, yaml_serde::Value>,
    #[serde(default)]
    encrypted_keys: BTreeMap<String, String>,
    #[serde(default)]
    read_from_secret: Option<BTreeMap<String, Vec<String>>>,
}

/// Variables from the env file. Values are always strings, like `String(value)` in JS.
#[derive(Clone, Default)]
pub struct Env {
    variables: HashMap<String, String>,
}

/// Prints the names only: the values are decrypted secrets.
impl std::fmt::Debug for Env {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("Env").field("names", &self.variables.keys()).finish_non_exhaustive()
    }
}

impl Env {
    /// Reads `ORION_ENV_FILE_PATH` with `ORION_ENV_SECRET_KEY`. Without a file path the env is empty
    /// and [`Env::get`] falls back to process variables.
    pub fn load() -> Result<Self, Error> {
        let Ok(path) = std::env::var("ORION_ENV_FILE_PATH") else {
            return Ok(Self::default());
        };
        Self::from_file(path, std::env::var("ORION_ENV_SECRET_KEY").ok().as_deref())
    }

    pub fn from_file(path: impl AsRef<Path>, secret_key: Option<&str>) -> Result<Self, Error> {
        let path = path.as_ref();
        let content = std::fs::read_to_string(path)
            .map_err(|_| Error::FileNotFound(path.display().to_string()))?;
        Self::from_yaml(&content, secret_key)
    }

    pub fn from_yaml(content: &str, secret_key: Option<&str>) -> Result<Self, Error> {
        let config: Config =
            yaml_serde::from_str(content).map_err(|error| Error::InvalidFile(error.to_string()))?;
        let (mut variables, secret_from_secrets) = read_secrets(config.read_from_secret.as_ref());
        let secret_key = secret_from_secrets.as_deref().or(secret_key);

        for (key, value) in config.clean_keys {
            variables.insert(key, value_to_string(value));
        }
        if config.encrypted_keys.is_empty() {
            return Ok(Self { variables });
        }

        let secret_key = secret_key.ok_or(Error::MissingSecretKey)?;
        for (key, encrypted) in config.encrypted_keys {
            let value = crypto::decrypt(secret_key, &encrypted).map_err(|error| match error {
                Error::SchemeMismatch => Error::SchemeMismatch,
                _ => Error::WrongKey(key.clone()),
            })?;
            variables.insert(key, value);
        }
        Ok(Self { variables })
    }

    /// The env file value, or the process variable. Same lookup as `internalGetEnv` in JS.
    pub fn get(&self, orion_name: &str, process_name: &str) -> Option<String> {
        self.variables
            .get(orion_name)
            .filter(|value| !value.is_empty())
            .cloned()
            .or_else(|| std::env::var(process_name).ok().filter(|value| !value.is_empty()))
    }

    /// A value from the env file only.
    pub fn var(&self, name: &str) -> Option<&str> {
        self.variables.get(name).map(String::as_str)
    }

    pub fn variables(&self) -> &HashMap<String, String> {
        &self.variables
    }
}

fn value_to_string(value: yaml_serde::Value) -> String {
    match value {
        yaml_serde::Value::String(value) => value,
        yaml_serde::Value::Null => String::new(),
        yaml_serde::Value::Bool(value) => value.to_string(),
        yaml_serde::Value::Number(value) => value.to_string(),
        other => serde_json::to_string(&other).unwrap_or_default(),
    }
}

/// `readFromSecret`: process variables holding JSON objects (e.g. AWS secrets).
/// A secret may also carry `ORION_ENV_SECRET_KEY`.
fn read_secrets(
    read_from_secret: Option<&BTreeMap<String, Vec<String>>>,
) -> (HashMap<String, String>, Option<String>) {
    let mut variables = HashMap::new();
    let mut secret_key = None;
    for (secret_name, keys) in read_from_secret.into_iter().flatten() {
        let Ok(raw) = std::env::var(secret_name) else {
            tracing::warn!("orion-env could not find the secret \"{secret_name}\" in the environment");
            continue;
        };
        let Ok(values) = serde_json::from_str::<HashMap<String, serde_json::Value>>(&raw) else {
            tracing::warn!("orion-env found the secret \"{secret_name}\" but it is not valid JSON");
            continue;
        };
        if let Some(serde_json::Value::String(key)) = values.get("ORION_ENV_SECRET_KEY") {
            secret_key = Some(key.clone());
        }
        for key in keys {
            match values.get(key) {
                Some(serde_json::Value::String(value)) => {
                    variables.insert(key.clone(), value.clone());
                }
                Some(value) => {
                    variables.insert(key.clone(), value.to_string());
                }
                None => tracing::warn!(
                    "orion-env could not find \"{key}\" in the secret \"{secret_name}\""
                ),
            }
        }
    }
    (variables, secret_key)
}
