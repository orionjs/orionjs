//! `bson::to_document` and friends as the driver writes and reads documents: not human
//! readable, so [`crate::date`] fields are BSON dates. `bson`'s own functions present themselves
//! as human readable, where those fields are ISO strings: a `$set` built with
//! `bson::to_document` writes a date as a string.

#![expect(deprecated, reason = "bson's human_readable option is what these functions set; its replacement wraps each value")]

use mongodb::bson::de::DeserializerOptions;
use mongodb::bson::ser::SerializerOptions;
use mongodb::bson::{self, Bson, Document};
use orionrs_core::Error;
use serde::Serialize;
use serde::de::DeserializeOwned;

fn serializer() -> SerializerOptions {
    SerializerOptions::builder().human_readable(false).build()
}

fn deserializer() -> DeserializerOptions {
    DeserializerOptions::builder().human_readable(false).build()
}

/// A value as a `Document`, as the driver would write it: for a `$set`, `doc! {"$set":
/// orionrs_mongo::to_document(&changes)?}`.
pub fn to_document<T: Serialize + ?Sized>(value: &T) -> orionrs_core::Result<Document> {
    bson::to_document_with_options(value, serializer())
        .map_err(|error| Error::internal(format!("Unable to serialize the document: {error}")))
}

/// A value as `Bson`, as the driver would write it: `doc! {"$set": {"startsAt":
/// orionrs_mongo::to_bson(&starts_at)?}}`.
pub fn to_bson<T: Serialize + ?Sized>(value: &T) -> orionrs_core::Result<Bson> {
    bson::to_bson_with_options(value, serializer())
        .map_err(|error| Error::internal(format!("Unable to serialize the value: {error}")))
}

/// A `T` from a document as the driver reads it.
pub fn from_document<T: DeserializeOwned>(document: Document) -> orionrs_core::Result<T> {
    bson::from_document_with_options(document, deserializer())
        .map_err(|error| Error::internal(format!("Unable to read the document: {error}")))
}

/// A `T` from a value as the driver reads it.
pub fn from_bson<T: DeserializeOwned>(value: Bson) -> orionrs_core::Result<T> {
    bson::from_bson_with_options(value, deserializer())
        .map_err(|error| Error::internal(format!("Unable to read the value: {error}")))
}

#[cfg(test)]
mod tests {
    use mongodb::bson::{Bson, DateTime, doc};
    use serde::{Deserialize, Serialize};

    #[derive(Serialize, Deserialize, Debug, PartialEq)]
    #[serde(rename_all = "camelCase")]
    struct Changes {
        #[serde(with = "crate::date")]
        starts_at: DateTime,
        #[serde(default, skip_serializing_if = "Option::is_none", with = "crate::date::option")]
        ends_at: Option<DateTime>,
    }

    /// `bson::to_document` writes these dates as strings; these write them as dates.
    #[test]
    fn writes_and_reads_dates_as_dates() {
        let at = DateTime::from_millis(1_785_844_800_123);
        let changes = Changes { starts_at: at, ends_at: Some(at) };
        assert!(matches!(mongodb::bson::to_document(&changes).unwrap().get("startsAt"), Some(Bson::String(_))));

        let document = super::to_document(&changes).unwrap();
        assert_eq!(document, doc! {"startsAt": at, "endsAt": at});
        assert_eq!(super::to_bson(&changes).unwrap(), Bson::Document(document.clone()));
        assert_eq!(super::from_document::<Changes>(document.clone()).unwrap(), changes);
        assert_eq!(super::from_bson::<Changes>(Bson::Document(document)).unwrap(), changes);
    }
}
