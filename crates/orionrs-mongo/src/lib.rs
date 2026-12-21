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

use mongodb::options::{ClientOptions, Tls};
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

/// The Node driver's pool size. The Rust driver defaults to 10 connections, which caps a busy
/// service well below what the same service did in Node.
const DEFAULT_MAX_POOL_SIZE: u32 = 100;

/// Connects to `mongo_url` / `MONGO_URL` and returns its default database. See
/// [`client_options`] for the options it uses.
pub async fn connect(env: &Env) -> Result<Database, Error> {
    connect_with(client_options(env, "main").await?)
}

/// Connects to `mongo_url_{name}` / `MONGO_URL_{NAME}`, like a named connection in JS.
pub async fn connect_named(env: &Env, name: &str) -> Result<Database, Error> {
    connect_with(client_options(env, name).await?)
}

/// Connects to `url`, with a pool of 100 connections (the Node driver's) unless the url sets
/// `maxPoolSize`, and the CA file in `MONGO_TLS_CA_FILE` (from the process) when the url enables
/// TLS without its own `tlsCAFile`. With the CA in the Orionjs env file, use
/// [`client_options_for_url`].
pub async fn connect_url(url: &str) -> Result<Database, Error> {
    let mut options = parse_url(url).await?;
    trust_ca_file(&mut options, std::env::var("MONGO_TLS_CA_FILE").ok().filter(|path| !path.is_empty()));
    connect_with(options)
}

/// The options of another url (a second cluster), like [`client_options`]: the pool of the
/// Node driver and the CA in `mongo_tls_ca_file` / `MONGO_TLS_CA_FILE` for a TLS url.
pub async fn client_options_for_url(env: &Env, url: &str) -> Result<ClientOptions, Error> {
    let mut options = parse_url(url).await?;
    trust_ca_file(&mut options, env.get("mongo_tls_ca_file", "MONGO_TLS_CA_FILE"));
    Ok(options)
}

/// The options [`connect`] (`name` = `"main"`) and [`connect_named`] use: the connection's url
/// with a pool of 100 connections unless it sets `maxPoolSize`, plus the CA file in `mongo_tls_ca_file` / `MONGO_TLS_CA_FILE` when
/// the url enables TLS and doesn't set `tlsCAFile` itself, for clusters with a private CA (what
/// `NODE_EXTRA_CA_CERTS` does in Node). Change them and connect with [`connect_with`]:
///
/// ```no_run
/// # async fn run(env: &orionrs_env::Env) -> Result<(), orionrs_mongo::Error> {
/// let mut options = orionrs_mongo::client_options(env, "main").await?;
/// options.app_name = Some("url-shortener".into());
/// let db = orionrs_mongo::connect_with(options)?;
/// # Ok(()) }
/// ```
pub async fn client_options(env: &Env, name: &str) -> Result<ClientOptions, Error> {
    client_options_for_url(env, &get_url(env, name)?).await
}

/// The CA file of a TLS connection that doesn't set its own.
fn trust_ca_file(options: &mut ClientOptions, ca_file: Option<String>) {
    if let Some(Tls::Enabled(tls)) = &mut options.tls
        && tls.ca_file_path.is_none()
        && let Some(ca_file) = ca_file
    {
        tls.ca_file_path = Some(ca_file.into());
    }
}

/// The options of a MongoDB url, with the pool size of the Node driver unless the url sets
/// `maxPoolSize`.
async fn parse_url(url: &str) -> Result<ClientOptions, Error> {
    let mut options = ClientOptions::parse(url).await?;
    options.max_pool_size = options.max_pool_size.or(Some(DEFAULT_MAX_POOL_SIZE));
    Ok(options)
}

/// Connects with `options` and returns their default database (the one in the url).
pub fn connect_with(options: ClientOptions) -> Result<Database, Error> {
    Client::with_options(options)?.default_database().ok_or(Error::MissingDatabase)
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

mod convert;
mod date_bson;
mod errors;
mod id;
mod indexes;
mod insert;

pub use convert::{from_bson, from_document, to_bson, to_document};
pub use errors::{MongoResultExt, error_code, is_duplicate_key, orion_error};
pub use id::{Id, IdPrefix};
pub use insert::InsertExt;
pub use indexes::{IndexConflicts, ensure_indexes, ensure_indexes_with};

const UNMISTAKABLE_CHARS: &[u8] = b"23456789ABCDEFGHJKLMNPQRSTWXYZabcdefghjkmnopqrstuvwxyz";

/// 17 unmistakable characters, the same as `generateId()` in `@orion-js/helpers`.
pub fn random_id() -> String {
    random_id_with_length(17)
}

/// `length` unmistakable characters, the same as `generateId(length)` in `@orion-js/helpers`.
pub fn random_id_with_length(length: usize) -> String {
    let mut rng = rand::rng();
    (0..length)
        .map(|_| UNMISTAKABLE_CHARS[rng.random_range(0..UNMISTAKABLE_CHARS.len())] as char)
        .collect()
}

/// A new `ObjectId` as a hex string: the `_id` `createCollection` generates in
/// `@orion-js/mongodb` when the collection has no `idPrefix` or `idGeneration`.
pub fn object_id() -> String {
    bson::oid::ObjectId::new().to_hex()
}

/// A JS number as the Node MongoDB driver writes it: an integer that fits in an int32 is an
/// int32, any other number (and `-0`) a double. Documents written from Rust then look like the
/// ones the app writes.
pub fn js_number(value: f64) -> bson::Bson {
    let is_int32 = value.fract() == 0.0 && (f64::from(i32::MIN)..=f64::from(i32::MAX)).contains(&value);
    if is_int32 && !(value == 0.0 && value.is_sign_negative()) {
        #[expect(clippy::cast_possible_truncation, reason = "an integer within the i32 range")]
        return bson::Bson::Int32(value as i32);
    }
    bson::Bson::Double(value)
}

/// Serde helper for a number written like [`js_number()`]. An `f64` becomes an int32 when it fits,
/// as the Node driver writes JS numbers. `#[serde(with = "orionrs_mongo::js_number")]`, or
/// `js_number::option` for an `Option<f64>`.
pub mod js_number {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer>(value: &f64, serializer: S) -> Result<S::Ok, S::Error> {
        super::js_number(*value).serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<f64, D::Error> {
        f64::deserialize(deserializer)
    }

    pub mod option {
        use serde::{Deserialize, Deserializer, Serialize, Serializer};

        pub fn serialize<S: Serializer>(value: &Option<f64>, serializer: S) -> Result<S::Ok, S::Error> {
            value.map(crate::js_number).serialize(serializer)
        }

        pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<f64>, D::Error> {
            Option::<f64>::deserialize(deserializer)
        }
    }
}

/// `document` without its `undefined` properties, nested ones too; in arrays they are `null`.
/// What an Orionjs collection writes for a JS object (its schema leaves `undefined` out),
/// where the Rust driver would write `undefined`, a deprecated BSON type. For params that came
/// from JS raw, before writing them.
pub fn remove_undefined(document: &mut bson::Document) {
    *document = std::mem::take(document)
        .into_iter()
        .filter(|(_, value)| *value != bson::Bson::Undefined)
        .map(|(key, mut value)| {
            remove_nested_undefined(&mut value);
            (key, value)
        })
        .collect();
}

fn remove_nested_undefined(value: &mut bson::Bson) {
    match value {
        bson::Bson::Document(document) => remove_undefined(document),
        bson::Bson::Array(items) => {
            for item in items {
                if *item == bson::Bson::Undefined {
                    *item = bson::Bson::Null;
                } else {
                    remove_nested_undefined(item);
                }
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(serde::Serialize, serde::Deserialize, Debug, PartialEq)]
    struct Prices {
        #[serde(with = "js_number")]
        whole: f64,
        #[serde(with = "js_number")]
        fraction: f64,
        #[serde(with = "js_number::option")]
        maybe: Option<f64>,
    }

    /// Like the Node driver: an int32 when it fits, a double otherwise; plain numbers in JSON.
    #[test]
    fn serializes_js_numbers_like_the_node_driver() {
        let prices = Prices { whole: 3.0, fraction: 3.5, maybe: Some(4.0) };
        let document = to_document(&prices).unwrap();
        assert_eq!(document, bson::doc! {"whole": 3, "fraction": 3.5, "maybe": 4});
        assert_eq!(from_document::<Prices>(document).unwrap(), prices);
        assert_eq!(serde_json::to_string(&prices).unwrap(), r#"{"whole":3,"fraction":3.5,"maybe":4}"#);
    }

    #[test]
    fn removes_undefined_like_orionjs_collections() {
        use bson::{Bson, doc};
        let mut document = doc! {"a": Bson::Undefined, "b": null, "c": {"d": Bson::Undefined, "e": 1}, "f": [Bson::Undefined, {"g": Bson::Undefined}]};
        remove_undefined(&mut document);
        assert_eq!(document, doc! {"b": null, "c": {"e": 1}, "f": [null, {}]});
    }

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
        assert_eq!(random_id_with_length(4).len(), 4);
    }

    #[test]
    fn writes_numbers_like_the_node_driver() {
        use bson::Bson;
        assert_eq!(js_number(5.0), Bson::Int32(5));
        assert_eq!(js_number(-2_147_483_648.0), Bson::Int32(i32::MIN));
        assert_eq!(js_number(2_147_483_648.0), Bson::Double(2_147_483_648.0));
        assert_eq!(js_number(1.5), Bson::Double(1.5));
        assert_eq!(js_number(-0.0), Bson::Double(-0.0));
        assert_eq!(js_number(0.0), Bson::Int32(0));
        assert!(matches!(js_number(f64::NAN), Bson::Double(value) if value.is_nan()));
    }

    #[test]
    fn object_ids_are_hex_strings() {
        let id = object_id();
        assert_eq!(bson::oid::ObjectId::parse_str(&id).unwrap().to_hex(), id);
    }

    #[tokio::test]
    async fn uses_the_pool_size_of_the_node_driver() {
        let options = parse_url("mongodb://localhost:3003/db").await.unwrap();
        assert_eq!(options.max_pool_size, Some(DEFAULT_MAX_POOL_SIZE));
        let options = parse_url("mongodb://localhost:3003/db?maxPoolSize=7").await.unwrap();
        assert_eq!(options.max_pool_size, Some(7));
    }

    #[tokio::test]
    async fn adds_the_ca_file_to_tls_connections() {
        let env = |url: &str| {
            let yaml = format!("cleanKeys:\n  mongo_url: '{url}'\n  mongo_tls_ca_file: /etc/ca.pem\nencryptedKeys: {{}}\n");
            orionrs_env::Env::from_yaml(&yaml, None).unwrap()
        };
        let ca_file = |options: &ClientOptions| match &options.tls {
            Some(Tls::Enabled(tls)) => tls.ca_file_path.clone(),
            _ => None,
        };

        let options = client_options(&env("mongodb://localhost:3003/db?tls=true"), "main").await.unwrap();
        assert_eq!(ca_file(&options), Some("/etc/ca.pem".into()));
        let options = client_options(&env("mongodb://localhost:3003/db?tls=true&tlsCAFile=/own.pem"), "main").await.unwrap();
        assert_eq!(ca_file(&options), Some("/own.pem".into()));
        let options = client_options(&env("mongodb://localhost:3003/db"), "main").await.unwrap();
        assert!(!matches!(options.tls, Some(Tls::Enabled(_))));

        // Another cluster's url, with the same CA.
        let other = client_options_for_url(&env("mongodb://unused"), "mongodb://other:27017/db?tls=true").await.unwrap();
        assert_eq!(ca_file(&other), Some("/etc/ca.pem".into()));
    }
}


/// Serde helper for dates: a BSON date in Mongo and an ISO string (`2025-01-01T00:00:00.000Z`)
/// in JSON, which is how Orionjs stores and returns dates.
///
/// It tells them apart by `is_human_readable`: the driver (`insert_one`, `find`, [`InsertExt`])
/// isn't, JSON is. Job params, Pulse events and the JSON and BSON modes of Echoes preserve
/// a JS `Date`. `bson::to_document` and `bson::to_bson` are human readable and write it as a
/// string: build documents for Mongo (a `$set`) with [`to_document`] and [`to_bson`].
///
/// Reading takes a date or an ISO string from any format, so records that hold the string
/// (jobs and Pulse events written by orionrs 5.2) still decode.
///
/// ```
/// #[derive(serde::Serialize, serde::Deserialize)]
/// struct Example {
///     #[serde(with = "orionrs_mongo::date")]
///     created_at: orionrs_mongo::bson::DateTime,
/// }
/// ```
pub mod date {
    use mongodb::bson::{Bson, DateTime};
    use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error};
    use time::{OffsetDateTime, format_description::well_known::Rfc3339, macros::format_description};

    /// The newtype that wraps the ISO string for a human readable serializer. JSON writes the
    /// string; [`to_bson_with_dates`] and the echoes serializer write a date instead.
    pub const NEWTYPE: &str = "$__orionrs_date";

    #[doc(hidden)]
    pub use crate::date_bson::{newtype_date, to_bson_with_dates};

    pub fn serialize<S: Serializer>(date: &DateTime, serializer: S) -> Result<S::Ok, S::Error> {
        if !serializer.is_human_readable() {
            return date.serialize(serializer);
        }
        let iso = to_iso_string(*date).map_err(serde::ser::Error::custom)?;
        serializer.serialize_newtype_struct(NEWTYPE, &iso)
    }

    /// A BSON date (a JS `Date` from echoes) or an ISO string, human readable or not.
    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<DateTime, D::Error> {
        match Bson::deserialize(deserializer)? {
            Bson::DateTime(date) => Ok(date),
            Bson::String(value) => parse_iso_string(&value).map_err(D::Error::custom),
            other => Err(D::Error::custom(format!("expected a date or an ISO string, found {other}"))),
        }
    }

    pub(crate) fn parse_iso_string(value: &str) -> Result<DateTime, String> {
        let parsed = OffsetDateTime::parse(value, &Rfc3339).map_err(|error| format!("{error}: {value}"))?;
        let millis = i64::try_from(parsed.unix_timestamp_nanos() / 1_000_000)
            .map_err(|_| format!("date out of range: {value}"))?;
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
        use mongodb::bson::{self, Bson, DateTime, doc};

        #[derive(serde::Serialize, serde::Deserialize, PartialEq, Debug)]
        struct Example {
            #[serde(with = "super")]
            created_at: DateTime,
        }

        #[derive(serde::Serialize, serde::Deserialize, PartialEq, Debug)]
        struct Optional {
            #[serde(default, with = "super::option")]
            ends_at: Option<DateTime>,
        }

        const ISO: &str = "2025-01-01T00:00:00.123Z";

        fn at() -> DateTime {
            DateTime::from_millis(1_735_689_600_123)
        }

        #[test]
        fn is_a_bson_date_in_mongo_and_an_iso_string_in_json() {
            let example = Example { created_at: at() };
            let document = bson::to_raw_document_buf(&example).unwrap();
            assert!(document.get_datetime("created_at").is_ok());
            assert_eq!(bson::from_slice::<Example>(document.as_bytes()).unwrap(), example);
            assert_eq!(crate::to_document(&example).unwrap(), doc! {"created_at": at()});
            assert_eq!(crate::to_bson(&Optional { ends_at: Some(at()) }).unwrap(), Bson::Document(doc! {"ends_at": at()}));

            let json = serde_json::to_string(&example).unwrap();
            assert_eq!(json, format!(r#"{{"created_at":"{ISO}"}}"#));
            assert_eq!(serde_json::to_value(&example).unwrap(), serde_json::json!({"created_at": ISO}));
            assert_eq!(serde_json::from_str::<Example>(&json).unwrap(), example);
            // bson's own functions are human readable: a string, as the module says.
            assert_eq!(bson::to_document(&example).unwrap(), doc! {"created_at": ISO});
        }

        /// Records written as strings decode where the driver reads, and dates decode where a
        /// human readable deserializer reads.
        #[test]
        fn reads_a_date_or_an_iso_string_in_both_modes() {
            let expected = Example { created_at: at() };
            for document in [doc! {"created_at": ISO}, doc! {"created_at": at()}] {
                assert_eq!(crate::from_document::<Example>(document.clone()).unwrap(), expected);
                assert_eq!(bson::from_document::<Example>(document.clone()).unwrap(), expected);
                let raw = bson::to_vec(&document).unwrap();
                assert_eq!(bson::from_slice::<Example>(&raw).unwrap(), expected);
            }
            let extended_json = serde_json::json!({"created_at": {"$date": ISO}});
            assert_eq!(serde_json::from_value::<Example>(extended_json).unwrap(), expected);
            assert!(crate::from_document::<Example>(doc! {"created_at": 1}).is_err());
            assert!(serde_json::from_str::<Example>(r#"{"created_at":"yesterday"}"#).is_err());

            let some = Optional { ends_at: Some(at()) };
            assert_eq!(crate::from_document::<Optional>(doc! {"ends_at": ISO}).unwrap(), some);
            assert_eq!(bson::from_document::<Optional>(doc! {"ends_at": at()}).unwrap(), some);
            assert_eq!(crate::from_document::<Optional>(doc! {"ends_at": null}).unwrap(), Optional { ends_at: None });
            assert_eq!(serde_json::to_string(&some).unwrap(), format!(r#"{{"ends_at":"{ISO}"}}"#));
        }
    }
}
