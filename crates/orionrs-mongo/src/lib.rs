//! The official MongoDB driver, connected the way Orionjs connects, plus Orionjs ids.
//! No schemas, validation or hooks: use `mongodb` directly.
//!
//! ```no_run
//! # async fn run() -> Result<(), orionrs_mongo::Error> {
//! use orionrs_mongo::bson::doc;
//! let env = orionrs_env::Env::load().unwrap();
//! let db = orionrs_mongo::connect(&env).await?;
//! let examples = db.collection::<orionrs_mongo::bson::Document>("examples");
//! examples.insert_one(doc! {"_id": orionrs_mongo::typed_id("ex"), "name": "hi"}).await?;
//! # Ok(()) }
//! ```

use mongodb::{Client, Database};
use orionrs_env::Env;
use rand::Rng;

pub use mongodb::{self, bson};

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    #[error("{0} is required")]
    MissingUrl(String),
    /// Without the url: it may have credentials.
    #[error("The MongoDB url has no database name")]
    MissingDatabase,
    #[error(transparent)]
    Mongo(#[from] mongodb::error::Error),
}

/// Connects to `mongo_url` / `MONGO_URL` and returns its default database.
pub async fn connect(env: &Env) -> Result<Database, Error> {
    connect_url(&get_url(env, "main")?).await
}

/// Connects to `mongo_url_{name}` / `MONGO_URL_{NAME}`, like a named connection in JS.
pub async fn connect_named(env: &Env, name: &str) -> Result<Database, Error> {
    connect_url(&get_url(env, name)?).await
}

pub async fn connect_url(url: &str) -> Result<Database, Error> {
    let client = Client::with_uri_str(url).await?;
    client
        .default_database()
        .ok_or(Error::MissingDatabase)
}

fn get_url(env: &Env, name: &str) -> Result<String, Error> {
    let (orion_name, process_name) = if name == "main" {
        ("mongo_url".to_string(), "MONGO_URL".to_string())
    } else {
        (format!("mongo_url_{}", name.to_lowercase()), format!("MONGO_URL_{}", name.to_uppercase()))
    };
    env.get(&orion_name, &process_name)
        .ok_or(Error::MissingUrl(process_name))
}

/// `{prefix}-{uuidv7}`, the same id as `typedId(prefix)` in `@orion-js/mongodb`.
pub fn typed_id(prefix: &str) -> String {
    format!("{prefix}-{}", uuid::Uuid::now_v7())
}

mod id;

pub use id::{Id, IdPrefix};

const UNMISTAKABLE_CHARS: &[u8] = b"23456789ABCDEFGHJKLMNPQRSTWXYZabcdefghjkmnopqrstuvwxyz";

/// 17 unmistakable characters, the same as `generateId()` in `@orion-js/helpers`.
pub fn random_id() -> String {
    let mut rng = rand::rng();
    (0..17)
        .map(|_| UNMISTAKABLE_CHARS[rng.random_range(0..UNMISTAKABLE_CHARS.len())] as char)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_ids_match_orionjs() {
        let id = typed_id("ex");
        let uuid = id.strip_prefix("ex-").unwrap();
        assert_eq!(uuid::Uuid::parse_str(uuid).unwrap().get_version_num(), 7);
    }

    #[test]
    fn random_ids_match_orionjs() {
        let id = random_id();
        assert_eq!(id.len(), 17);
        assert!(id.bytes().all(|byte| UNMISTAKABLE_CHARS.contains(&byte)));
    }
}

/// Serde helper for dates: a BSON date in Mongo and an ISO string (`2025-01-01T00:00:00.000Z`)
/// in JSON, which is how Orionjs stores and returns dates.
///
/// ```
/// #[derive(serde::Serialize, serde::Deserialize)]
/// struct Example {
///     #[serde(with = "orionrs_mongo::date")]
///     created_at: orionrs_mongo::bson::DateTime,
/// }
/// ```
pub mod date {
    use mongodb::bson::DateTime;
    use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error};
    use time::{OffsetDateTime, format_description::well_known::Rfc3339, macros::format_description};

    pub fn serialize<S: Serializer>(date: &DateTime, serializer: S) -> Result<S::Ok, S::Error> {
        if !serializer.is_human_readable() {
            return date.serialize(serializer);
        }
        serializer.serialize_str(&to_iso_string(*date).map_err(serde::ser::Error::custom)?)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<DateTime, D::Error> {
        if !deserializer.is_human_readable() {
            return DateTime::deserialize(deserializer);
        }
        let value = String::deserialize(deserializer)?;
        let parsed = OffsetDateTime::parse(&value, &Rfc3339).map_err(D::Error::custom)?;
        let millis = i64::try_from(parsed.unix_timestamp_nanos() / 1_000_000)
            .map_err(|_| D::Error::custom(format!("date out of range: {value}")))?;
        Ok(DateTime::from_millis(millis))
    }

    /// Same output as `Date.prototype.toISOString()`.
    pub fn to_iso_string(date: DateTime) -> Result<String, time::Error> {
        let nanos = i128::from(date.timestamp_millis()) * 1_000_000;
        let format = format_description!(
            "[year]-[month]-[day]T[hour]:[minute]:[second].[subsecond digits:3]Z"
        );
        Ok(OffsetDateTime::from_unix_timestamp_nanos(nanos)?.format(&format)?)
    }

    /// The same for optional dates: `#[serde(default, with = "orionrs_mongo::date::option")]`.
    pub mod option {
        use mongodb::bson::DateTime;
        use serde::{Deserialize, Deserializer, Serializer};

        pub fn serialize<S: Serializer>(date: &Option<DateTime>, serializer: S) -> Result<S::Ok, S::Error> {
            match date {
                Some(date) => super::serialize(date, serializer),
                None => serializer.serialize_none(),
            }
        }

        pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<DateTime>, D::Error> {
            #[derive(Deserialize)]
            struct Wrapper(#[serde(with = "super")] DateTime);
            Ok(Option::<Wrapper>::deserialize(deserializer)?.map(|Wrapper(date)| date))
        }
    }

    #[cfg(test)]
    mod tests {
        use mongodb::bson::{self, DateTime};

        #[derive(serde::Serialize, serde::Deserialize, PartialEq, Debug)]
        struct Example {
            #[serde(with = "super")]
            created_at: DateTime,
        }

        #[test]
        fn is_a_bson_date_in_mongo_and_an_iso_string_in_json() {
            let example = Example { created_at: DateTime::from_millis(1_735_689_600_123) };
            let document = bson::to_raw_document_buf(&example).unwrap();
            assert!(document.get_datetime("created_at").is_ok());
            assert_eq!(bson::from_slice::<Example>(document.as_bytes()).unwrap(), example);

            let json = serde_json::to_string(&example).unwrap();
            assert_eq!(json, r#"{"created_at":"2025-01-01T00:00:00.123Z"}"#);
            assert_eq!(serde_json::from_str::<Example>(&json).unwrap(), example);
        }
    }
}
