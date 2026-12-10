//! MongoDB errors as Orionjs collections throw them (`handleError` of `@orion-js/mongodb`).

use std::sync::LazyLock;

use mongodb::error::{ErrorKind, InsertManyError, WriteFailure};
use regex::Regex;

/// The regex of `handleError`, which reads the index of a duplicate key error.
static DUPLICATE_INDEX: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"(?i)index: (?:.*\.)?\$?(?:((?-u:[_a-z0-9])*)(?:_[0-9]*)|((?-u:[_a-z0-9])*))\s*dup key").ok());
/// Splits a compound index name (`userId_1_email_1`) into its fields.
static INDEX_FIELDS: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"_[_a-z0-9]_").ok());

/// `error` as Orionjs collections throw it: a duplicate key is a `ValidationError` with
/// `notUnique` for each field of the index (`{email: notUnique}`), and anything else an internal
/// error with the server's message, like the Node driver's `error.message`.
pub fn orion_error(error: &mongodb::error::Error) -> orionrs_core::Error {
    let Some((code, message)) = server_error(error) else { return orionrs_core::Error::Internal(error.to_string()) };
    if code == 11000
        && let Some(fields) = duplicate_fields(message)
    {
        return orionrs_core::Error::validation(fields.into_iter().map(|field| (field, "notUnique")));
    }
    orionrs_core::Error::Internal(message.to_string())
}

/// [`orion_error`] for results: `examples.insert_one(example).await.mongo()?`.
pub trait MongoResultExt<T> {
    fn mongo(self) -> orionrs_core::Result<T>;
}

impl<T> MongoResultExt<T> for Result<T, mongodb::error::Error> {
    fn mongo(self) -> orionrs_core::Result<T> {
        self.map_err(|error| orion_error(&error))
    }
}

/// The code the server answered with (`11000` for a duplicate key, `112` for a write conflict),
/// which the driver doesn't expose: of the command, the write, the first failed write of an
/// `insert_many`, or the write concern. `None` for errors that aren't the server's (network,
/// serialization...). Read the labels (`TransientTransactionError`...) with
/// `error.contains_label(...)`, before converting the error with [`MongoResultExt::mongo`].
pub fn error_code(error: &mongodb::error::Error) -> Option<i32> {
    server_error(error).map(|(code, _)| code)
}

/// A unique index refused the write (code `11000`).
pub fn is_duplicate_key(error: &mongodb::error::Error) -> bool {
    error_code(error) == Some(11000)
}

/// The code and message the server answered.
fn server_error(error: &mongodb::error::Error) -> Option<(i32, &str)> {
    match error.kind.as_ref() {
        ErrorKind::Command(error) => Some((error.code, &error.message)),
        ErrorKind::Write(WriteFailure::WriteError(error)) => Some((error.code, &error.message)),
        ErrorKind::InsertMany(InsertManyError { write_errors: Some(errors), .. }) if !errors.is_empty() => {
            errors.first().map(|error| (error.code, error.message.as_str()))
        }
        ErrorKind::Write(WriteFailure::WriteConcernError(error))
        | ErrorKind::InsertMany(InsertManyError { write_concern_error: Some(error), .. }) => Some((error.code, &error.message)),
        _ => None,
    }
}

/// The fields of the index in a duplicate key message, each once.
fn duplicate_fields(message: &str) -> Option<Vec<String>> {
    let captures = DUPLICATE_INDEX.as_ref()?.captures(message)?;
    let name = [captures.get(1), captures.get(2)].into_iter().flatten().map(|name| name.as_str()).find(|name| !name.is_empty())?;
    let mut fields: Vec<String> = Vec::new();
    for field in INDEX_FIELDS.as_ref()?.split(name) {
        if !fields.iter().any(|known| known == field) {
            fields.push(field.to_string());
        }
    }
    Some(fields)
}

#[cfg(test)]
mod tests {
    use mongodb::bson::{Document, doc};
    use mongodb::options::IndexOptions;
    use mongodb::{Client, IndexModel};

    use super::{MongoResultExt, duplicate_fields};

    /// What an Orionjs collection throws for the same writes.
    #[tokio::test]
    async fn answers_like_orionjs_collections() {
        let client = Client::with_uri_str("mongodb://localhost:3003/?directConnection=true").await.unwrap();
        let db = client.database("orionrs_test_mongo_errors");
        db.drop().await.unwrap();
        let users = db.collection::<Document>("users");
        let unique = IndexOptions::builder().unique(true).build();
        users.create_index(IndexModel::builder().keys(doc! {"userId": 1, "websiteId": 1}).options(unique).build()).await.unwrap();
        users.insert_one(doc! {"_id": "a", "userId": "u", "websiteId": "w"}).await.unwrap();

        let error = users.insert_one(doc! {"userId": "u", "websiteId": "w"}).await.mongo().unwrap_err();
        assert_eq!(error.message(), "Validation Error: {userId: notUnique, websiteId: notUnique}");
        let error = users.insert_many([doc! {"userId": "v"}, doc! {"userId": "u", "websiteId": "w"}]).await.mongo().unwrap_err();
        assert_eq!(error.message(), "Validation Error: {userId: notUnique, websiteId: notUnique}");
        let error = users.update_one(doc! {"_id": "a"}, doc! {"$bad": {"a": 1}}).await.mongo().unwrap_err();
        assert!(matches!(&error, orionrs_core::Error::Internal(message) if message.starts_with("Unknown modifier: $bad")), "{error:?}");

        let error = users.insert_one(doc! {"_id": "a"}).await.unwrap_err();
        assert!(super::is_duplicate_key(&error));
        let error = users.update_one(doc! {"_id": "a"}, doc! {"$bad": {"a": 1}}).await.unwrap_err();
        assert_eq!(super::error_code(&error), Some(9));
        assert!(!super::is_duplicate_key(&error));
        db.drop().await.unwrap();
    }

    /// What the regex of `handleError` reads, checked against JS.
    #[test]
    fn reads_the_index_like_orionjs() {
        let fields = |message: &str| duplicate_fields(message).unwrap_or_default();
        let message = r#"E11000 duplicate key error collection: app.users index: email_1 dup key: { email: "a@b.c" }"#;
        assert_eq!(fields(message), ["email"]);
        let message = r#"E11000 duplicate key error collection: app.users index: userId_1_websiteId_1 dup key: { userId: "u", websiteId: "w" }"#;
        assert_eq!(fields(message), ["userId", "websiteId"]);
        assert_eq!(fields("E11000 duplicate key error index: app.users.$email_1  dup key: { : \"a\" }"), ["email"]);
        assert_eq!(fields("E11000 duplicate key error collection: app.users index: emailUnique dup key: { email: 1 }"), ["emailUnique"]);
        assert_eq!(fields("E11000 duplicate key error collection: app.x index: a_1_a_1 dup key: {}"), ["a"]);
        assert!(duplicate_fields("E11000 duplicate key error collection: app.x index: a_1_a_-1 dup key: {}").is_none());
        assert!(duplicate_fields("E11000 duplicate key error collection: app.x index: my-index dup key: {}").is_none());
    }
}
