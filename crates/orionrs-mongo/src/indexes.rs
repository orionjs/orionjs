//! The indexes of a collection, created on start like `createCollection` does in JS.

use std::collections::HashSet;

use futures_util::TryStreamExt as _;
use mongodb::bson::Bson;
use mongodb::error::{Error as MongoError, ErrorKind};
use mongodb::{Collection, IndexModel};

/// `IndexOptionsConflict` and `IndexKeySpecsConflict`: an index with these keys or this name
/// exists with other options.
const CONFLICT_CODES: [i32; 2] = [85, 86];

/// Creates the indexes of a collection, like `createCollection({indexes})` in
/// `@orion-js/mongodb` does on start:
///
/// - an index that exists with other options is dropped and created again;
/// - an index that can't be created is logged as a warning and the rest are still created,
///   so a bad index doesn't stop the service;
/// - indexes in the collection that aren't in `indexes` are logged as a warning.
///
/// ```no_run
/// # async fn run(db: orionrs_mongo::mongodb::Database) {
/// use orionrs_mongo::bson::{Document, doc};
/// use orionrs_mongo::mongodb::IndexModel;
/// use orionrs_mongo::mongodb::options::IndexOptions;
///
/// let links = db.collection::<Document>("links");
/// orionrs_mongo::ensure_indexes(&links, [
///     IndexModel::builder()
///         .keys(doc! {"identifier": 1})
///         .options(IndexOptions::builder().unique(true).build())
///         .build(),
/// ])
/// .await;
/// # }
/// ```
pub async fn ensure_indexes<T: Send + Sync>(collection: &Collection<T>, indexes: impl IntoIterator<Item = IndexModel>) {
    ensure_indexes_with(collection, indexes, IndexConflicts::Replace).await;
}

/// What [`ensure_indexes_with`] does with an index that exists with other options.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum IndexConflicts {
    /// Drops it and creates the declared one, like `@orion-js/mongodb` (the default).
    #[default]
    Replace,
    /// Leaves it and logs a warning, for a collection where rebuilding an index is too
    /// expensive to happen on start (a large collection in production): change it by hand.
    Log,
}

/// [`ensure_indexes`], choosing what happens to an index that exists with other options.
pub async fn ensure_indexes_with<T: Send + Sync>(
    collection: &Collection<T>,
    indexes: impl IntoIterator<Item = IndexModel>,
    conflicts: IndexConflicts,
) {
    let mut declared = HashSet::new();
    for index in indexes {
        declared.insert(get_index_name(&index));
        let keys = index.keys.clone();
        if let Err(error) = create_or_replace_index(collection, index, conflicts).await {
            tracing::warn!(
                collection = collection.name(),
                %keys,
                %error,
                "Failed to create an index of the collection. The server will continue"
            );
        }
    }
    if declared.is_empty() {
        return;
    }
    match collection.list_index_names().await {
        Ok(existing) => {
            let unexpected: Vec<String> =
                existing.into_iter().filter(|name| name != "_id_" && !declared.contains(name)).collect();
            if !unexpected.is_empty() {
                tracing::warn!(
                    collection = collection.name(),
                    indexes = unexpected.join(", "),
                    "Unexpected indexes found in the collection. Delete them or add them to the collection's indexes"
                );
            }
        }
        Err(error) => tracing::warn!(collection = collection.name(), %error, "Unable to list the indexes"),
    }
}

/// The index's name, or the one MongoDB gives it: `field_value` for each key.
fn get_index_name(index: &IndexModel) -> String {
    if let Some(name) = index.options.as_ref().and_then(|options| options.name.clone()) {
        return name;
    }
    let parts: Vec<String> = index
        .keys
        .iter()
        .map(|(field, value)| match value {
            Bson::String(value) => format!("{field}_{value}"),
            other => format!("{field}_{other}"),
        })
        .collect();
    parts.join("_")
}

/// Creates the index, replacing the one in the way. If the new one can't be created, the old
/// one is created again, so the collection doesn't lose it.
async fn create_or_replace_index<T: Send + Sync>(
    collection: &Collection<T>,
    index: IndexModel,
    conflicts: IndexConflicts,
) -> Result<(), MongoError> {
    let Err(error) = collection.create_index(index.clone()).await else { return Ok(()) };
    let Some(name) = get_conflicting_index(&error, &index) else { return Err(error) };
    if conflicts == IndexConflicts::Log {
        tracing::warn!(
            collection = collection.name(),
            index = name,
            %error,
            "An index exists with other options; it was not replaced. Update it by hand"
        );
        return Ok(());
    }
    let existing: Vec<IndexModel> = collection.list_indexes().await?.try_collect().await?;
    let is_named = |existing: &IndexModel| existing.options.as_ref().and_then(|options| options.name.as_deref()) == Some(&name);
    // An equivalent index with another name and other options: the only index with these keys.
    let same_keys = || {
        // In order: `{a: 1, b: 1}` isn't `{b: 1, a: 1}`.
        let mut matches = existing.iter().filter(|existing| existing.keys.iter().eq(index.keys.iter()));
        matches.next().filter(|_| matches.next().is_none()).cloned()
    };
    // Only an index this collection has, which can be restored, is dropped.
    let Some(old) = existing.iter().find(|existing| is_named(existing)).cloned().or_else(same_keys) else { return Err(error) };
    let name = old.options.as_ref().and_then(|options| options.name.clone()).unwrap_or(name);
    tracing::info!(collection = collection.name(), index = name, "Will delete index to create the new version");
    collection.drop_index(&name).await?;
    if let Err(error) = collection.create_index(index).await {
        if let Err(restore_error) = collection.create_index(old).await {
            tracing::error!(collection = collection.name(), index = name, %restore_error, "Unable to restore the previous index");
        }
        return Err(error);
    }
    tracing::info!(collection = collection.name(), index = name, "Index updated correctly");
    Ok(())
}

/// The name of the existing index in the way: the one in the message when it has another name,
/// or the requested index's own name when the conflict is over its name.
fn get_conflicting_index(error: &MongoError, index: &IndexModel) -> Option<String> {
    let ErrorKind::Command(command) = error.kind.as_ref() else { return None };
    if !CONFLICT_CODES.contains(&command.code) {
        return None;
    }
    match command.message.strip_prefix("Index already exists with a different name: ") {
        Some(name) => Some(name.to_string()),
        None => Some(get_index_name(index)),
    }
}

#[cfg(test)]
mod tests {
    use mongodb::bson::{Document, doc};
    use mongodb::options::IndexOptions;
    use mongodb::{Client, IndexModel};

    use super::{IndexConflicts, ensure_indexes, ensure_indexes_with};

    #[tokio::test]
    async fn creates_and_replaces_indexes_like_orionjs() {
        let client = Client::with_uri_str("mongodb://localhost:3003/?directConnection=true").await.unwrap();
        let db = client.database("orionrs_test_mongo_indexes");
        db.drop().await.unwrap();
        let links = db.collection::<Document>("links");
        links.create_index(IndexModel::builder().keys(doc! {"identifier": 1}).build()).await.unwrap();
        links.create_index(IndexModel::builder().keys(doc! {"old": 1}).build()).await.unwrap();

        let unique = IndexOptions::builder().unique(true).build();
        ensure_indexes(&links, [
            IndexModel::builder().keys(doc! {"identifier": 1}).options(unique).build(),
            IndexModel::builder().keys(doc! {"createdAt": -1}).build(),
        ])
        .await;

        let indexes: Vec<IndexModel> = {
            use futures_util::TryStreamExt;
            links.list_indexes().await.unwrap().try_collect().await.unwrap()
        };
        let identifier = indexes.iter().find(|index| index.keys == doc! {"identifier": 1}).unwrap();
        assert_eq!(identifier.options.as_ref().and_then(|options| options.unique), Some(true));
        let mut names = links.list_index_names().await.unwrap();
        names.sort();
        assert_eq!(names, ["_id_", "createdAt_-1", "identifier_1", "old_1"]);

        // A unique index that can't be built keeps the previous index.
        let codes = db.collection::<Document>("codes");
        codes.insert_many([doc! {"code": "a"}, doc! {"code": "a"}]).await.unwrap();
        codes.create_index(IndexModel::builder().keys(doc! {"code": 1}).build()).await.unwrap();
        let unique = IndexOptions::builder().unique(true).build();
        ensure_indexes(&codes, [IndexModel::builder().keys(doc! {"code": 1}).options(unique).build()]).await;
        assert!(codes.list_index_names().await.unwrap().contains(&"code_1".to_string()));

        // An equivalent index with another name and other options is replaced.
        let ttl = |seconds| IndexOptions::builder().expire_after(std::time::Duration::from_secs(seconds));
        let legacy = ttl(10).name("legacy".to_string()).build();
        codes.create_index(IndexModel::builder().keys(doc! {"other": 1}).options(legacy).build()).await.unwrap();
        ensure_indexes(&codes, [IndexModel::builder().keys(doc! {"other": 1}).options(ttl(20).build()).build()]).await;
        let names = codes.list_index_names().await.unwrap();
        assert!(names.contains(&"other_1".to_string()) && !names.contains(&"legacy".to_string()), "{names:?}");

        // With `IndexConflicts::Log`, an index with other options is left as it is.
        let logs = db.collection::<Document>("logs");
        logs.create_index(IndexModel::builder().keys(doc! {"at": 1}).build()).await.unwrap();
        let unique = IndexOptions::builder().unique(true).build();
        let declared = [IndexModel::builder().keys(doc! {"at": 1}).options(unique).build(), IndexModel::builder().keys(doc! {"by": 1}).build()];
        ensure_indexes_with(&logs, declared, IndexConflicts::Log).await;
        let indexes: Vec<IndexModel> = {
            use futures_util::TryStreamExt;
            logs.list_indexes().await.unwrap().try_collect().await.unwrap()
        };
        let at = indexes.iter().find(|index| index.keys == doc! {"at": 1}).unwrap();
        assert_eq!(at.options.as_ref().and_then(|options| options.unique), None);
        assert!(indexes.iter().any(|index| index.keys == doc! {"by": 1}));
        db.drop().await.unwrap();
    }
}
