//! Inserts that keep `_id` a string, like the ids of Orionjs collections.

use std::future::Future;

use mongodb::Collection;
use mongodb::bson::{self, RawDocumentBuf};
use orionrs_core::Error;
use serde::Serialize;

use crate::MongoResultExt;

/// Inserts like an Orionjs collection: every document has a string `_id`, and errors are the
/// collection's (`{email: notUnique}` for a duplicate key, see [`crate::orion_error`]).
///
/// The driver's `insert_one` and `insert_many` store a document without `_id` (or with an
/// `Option` id left out) with an `ObjectId`, which Orionjs never writes: `findOne({_id})` with
/// its string doesn't find it. These refuse such a document before writing it.
///
/// ```no_run
/// use orionrs_mongo::mongodb::Collection;
/// use orionrs_mongo::{Id, IdPrefix, InsertExt};
///
/// #[derive(serde::Serialize)]
/// struct Example {
///     #[serde(rename = "_id")]
///     id: Id<Example>,
///     name: String,
/// }
///
/// impl IdPrefix for Example {
///     const PREFIX: &'static str = "ex";
/// }
///
/// # async fn run(examples: Collection<Example>) -> orionrs_core::Result<()> {
/// let id = examples.insert(&Example { id: Id::new(), name: "hi".into() }).await?;
/// # let _ = id;
/// # Ok(()) }
/// ```
pub trait InsertExt {
    type Model;

    /// Inserts `document` and returns its `_id`, like `insertOne` in Orionjs.
    fn insert(&self, document: &Self::Model) -> impl Future<Output = orionrs_core::Result<String>> + Send;

    /// Inserts `documents` in order and returns their `_id`s, like `insertMany` in Orionjs.
    fn insert_all(&self, documents: &[Self::Model]) -> impl Future<Output = orionrs_core::Result<Vec<String>>> + Send;
}

impl<T: Serialize + Send + Sync> InsertExt for Collection<T> {
    type Model = T;

    async fn insert(&self, document: &T) -> orionrs_core::Result<String> {
        let (id, document) = with_string_id(document)?;
        self.clone_with_type::<RawDocumentBuf>().insert_one(document).await.mongo()?;
        Ok(id)
    }

    async fn insert_all(&self, documents: &[T]) -> orionrs_core::Result<Vec<String>> {
        let (ids, documents): (Vec<String>, Vec<RawDocumentBuf>) =
            documents.iter().map(with_string_id).collect::<orionrs_core::Result<Vec<_>>>()?.into_iter().unzip();
        if !documents.is_empty() {
            self.clone_with_type::<RawDocumentBuf>().insert_many(documents).await.mongo()?;
        }
        Ok(ids)
    }
}

/// The document as BSON, with its `_id` if it is a non-empty string.
/// The document as the driver writes it, with its `_id` if it is a non-empty string. The raw
/// serializer, like the driver's own `insert_one`, isn't human readable: dates stay BSON dates
/// (`orionrs_mongo::date` writes an ISO string only to a human readable serializer).
fn with_string_id<T: Serialize>(document: &T) -> orionrs_core::Result<(String, RawDocumentBuf)> {
    let document = bson::to_raw_document_buf(document)
        .map_err(|error| Error::internal(format!("Unable to serialize the document: {error}")))?;
    match document.get_str("_id") {
        Ok(id) if !id.is_empty() => Ok((id.to_string(), document)),
        _ => Err(Error::internal(
            "The document needs a string _id, like the ones of Orionjs collections (Id::new(), random_id() or object_id())",
        )),
    }
}

#[cfg(test)]
mod tests {
    use mongodb::Client;
    use mongodb::bson::{Document, doc};
    use serde::Serialize;

    use super::InsertExt;
    use crate::{Id, IdPrefix};

    #[derive(Serialize)]
    struct Example {
        #[serde(rename = "_id")]
        id: Id<Example>,
        email: String,
    }

    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Reservation {
        #[serde(rename = "_id")]
        id: String,
        #[serde(with = "crate::date")]
        starts_at: mongodb::bson::DateTime,
    }

    /// Dates of `orionrs_mongo::date` are stored as BSON dates, like the driver's `insert_one`
    /// writes them, not as the ISO string they are in JSON.
    #[tokio::test]
    async fn stores_dates_as_dates() {
        let client = Client::with_uri_str("mongodb://localhost:3003/?directConnection=true").await.unwrap();
        let db = client.database("orionrs_test_mongo_insert_dates");
        db.drop().await.unwrap();
        let at = mongodb::bson::DateTime::from_millis(1_785_844_800_123);
        let reservations = db.collection::<Reservation>("reservations");
        reservations.insert(&Reservation { id: "r1".into(), starts_at: at }).await.unwrap();
        reservations.insert_all(&[Reservation { id: "r2".into(), starts_at: at }]).await.unwrap();
        let raw = db.collection::<Document>("reservations");
        for id in ["r1", "r2"] {
            let stored = raw.find_one(doc! {"_id": id}).await.unwrap().unwrap();
            assert_eq!(stored.get_datetime("startsAt").unwrap(), &at, "{stored:?}");
        }
        db.drop().await.unwrap();
    }

    impl IdPrefix for Example {
        const PREFIX: &'static str = "ex";
    }

    #[derive(Serialize)]
    struct WithoutId {
        email: String,
    }

    #[derive(Serialize)]
    struct OptionalId {
        #[serde(rename = "_id", skip_serializing_if = "Option::is_none")]
        id: Option<String>,
    }

    #[tokio::test]
    async fn inserts_only_documents_with_a_string_id() {
        let client = Client::with_uri_str("mongodb://localhost:3003/?directConnection=true").await.unwrap();
        let db = client.database("orionrs_test_mongo_insert");
        db.drop().await.unwrap();
        let examples = db.collection::<Example>("examples");
        let raw = db.collection::<Document>("examples");
        let unique = mongodb::options::IndexOptions::builder().unique(true).build();
        raw.create_index(mongodb::IndexModel::builder().keys(doc! {"email": 1}).options(unique).build()).await.unwrap();

        let example = Example { id: Id::new(), email: "a@b.c".into() };
        assert_eq!(examples.insert(&example).await.unwrap(), example.id.as_str());
        let stored = raw.find_one(doc! {"_id": example.id.as_str()}).await.unwrap().unwrap();
        assert_eq!(stored.get_str("email").unwrap(), "a@b.c");

        let more = [Example { id: Id::new(), email: "b@b.c".into() }, Example { id: Id::new(), email: "c@b.c".into() }];
        let ids = examples.insert_all(&more).await.unwrap();
        assert_eq!(ids, [more[0].id.as_str(), more[1].id.as_str()]);
        assert!(examples.insert_all(&[]).await.unwrap().is_empty());

        let duplicate = Example { id: Id::new(), email: "a@b.c".into() };
        assert_eq!(examples.insert(&duplicate).await.unwrap_err().message(), "Validation Error: {email: notUnique}");

        let missing = db.collection::<WithoutId>("examples").insert(&WithoutId { email: "d@b.c".into() }).await.unwrap_err();
        assert!(missing.message().starts_with("The document needs a string _id"), "{missing:?}");
        let empty = db.collection::<OptionalId>("examples").insert(&OptionalId { id: None }).await.unwrap_err();
        assert!(empty.message().starts_with("The document needs a string _id"));
        assert_eq!(raw.count_documents(doc! {}).await.unwrap(), 3);
        db.drop().await.unwrap();
    }
}
