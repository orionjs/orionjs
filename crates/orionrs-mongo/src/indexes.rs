//! The indexes of a collection, created on start like `createCollection` does in JS.

use std::collections::HashSet;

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
    let mut names = HashSet::new();
    for index in indexes {
        let keys = index.keys.clone();
        match create_or_replace_index(collection, index).await {
            Ok(name) => {
                names.insert(name);
            }
            Err(error) => tracing::warn!(
                collection = collection.name(),
                %keys,
                %error,
                "Failed to create an index of the collection. The server will continue"
            ),
        }
    }
    if names.is_empty() {
        return;
    }
    match collection.list_index_names().await {
        Ok(existing) => {
            let unexpected: Vec<String> =
                existing.into_iter().filter(|name| name != "_id_" && !names.contains(name)).collect();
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

async fn create_or_replace_index<T: Send + Sync>(
    collection: &Collection<T>,
    index: IndexModel,
) -> Result<String, MongoError> {
    let error = match collection.create_index(index.clone()).await {
        Ok(created) => return Ok(created.index_name),
        Err(error) => error,
    };
    let Some(name) = get_conflicting_index(&error) else { return Err(error) };
    tracing::info!(collection = collection.name(), index = name, "Will delete index to create the new version");
    collection.drop_index(&name).await?;
    let created = collection.create_index(index).await?;
    tracing::info!(collection = collection.name(), index = name, "Index updated correctly");
    Ok(created.index_name)
}

/// The name of the index in the way, read from the error message like the JS package does.
fn get_conflicting_index(error: &MongoError) -> Option<String> {
    let ErrorKind::Command(command) = error.kind.as_ref() else { return None };
    if !CONFLICT_CODES.contains(&command.code) {
        return None;
    }
    let name = command.message.split("name: \"").nth(1)?.split('"').next()?;
    Some(name.to_string())
}

#[cfg(test)]
mod tests {
    use mongodb::bson::{Document, doc};
    use mongodb::options::IndexOptions;
    use mongodb::{Client, IndexModel};

    use super::ensure_indexes;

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
        db.drop().await.unwrap();
    }
}
