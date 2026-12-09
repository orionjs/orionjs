//! The dogs collections, read and written exactly like `JobsRepo` and `JobsHistoryRepo` in
//! `@orion-js/dogs`, so Rust services and Node workers can share them.

mod claim;
mod events;
mod maintenance;
#[cfg(test)]
mod tests;
mod writes;

use std::sync::Arc;
use std::time::Duration;

use orionrs_core::{Result, ResultExt};
use orionrs_mongo::bson::{Document, doc};
use orionrs_mongo::mongodb::error::{Error as MongoError, ErrorKind};
use orionrs_mongo::mongodb::options::IndexOptions;
use orionrs_mongo::mongodb::{Collection, Database, IndexModel};
use tokio::sync::OnceCell;

pub(crate) use claim::{AcquisitionHint, Claimed};
pub(crate) use events::EventRecord;
pub(crate) use writes::HistoryEntry;

/// The collection of the jobs' records (their schedule and lock), the same as dogs'.
pub const RECORDS_COLLECTION: &str = "orionjs.jobs_dogs_records";
/// The collection of the jobs' executions, the same as dogs'.
pub const HISTORY_COLLECTION: &str = "orionjs.jobs_dogs_history";
const LOCK_ID_INDEX_NAME: &str = "jobs_dogs_records_lock_id";
const PARTITION_JOB_NAME_INDEX_NAME: &str =
    "jobs_dogs_records_partition_job_name_priority_next_run";
const PARTITION_PRIORITY_INDEX_NAME: &str = "jobs_dogs_records_partition_priority_next_run";
const SORTED_UPDATE_ONE_MIN_WIRE_VERSION: i64 = 25;
const INDEX_OPTIONS_CONFLICT: i32 = 85;
const INDEX_KEY_SPECS_CONFLICT: i32 = 86;

#[derive(Clone)]
pub(crate) struct JobsRepo {
    db: Database,
    pub(crate) records: Collection<Document>,
    history: Collection<Document>,
    indexes: Arc<OnceCell<()>>,
    /// Set once the unique `uniqueIdentifier` index exists (or conflicts with one that does).
    unique_identifier_index: Arc<OnceCell<()>>,
    sorted_update_one: Arc<OnceCell<bool>>,
}

impl JobsRepo {
    pub(crate) fn new(db: Database) -> Self {
        Self {
            records: db.collection(RECORDS_COLLECTION),
            history: db.collection(HISTORY_COLLECTION),
            db,
            indexes: Arc::default(),
            unique_identifier_index: Arc::default(),
            sorted_update_one: Arc::default(),
        }
    }

    /// Creates the same indexes as dogs, once. A conflicting index is reported and kept: dogs
    /// replaces it on its next start.
    pub(crate) async fn ensure_indexes(&self) {
        self.indexes.get_or_init(|| self.create_indexes()).await;
    }

    /// Creates the unique `uniqueIdentifier` index that keyed writes rely on to skip duplicates.
    /// A failure is returned and not remembered, so the next keyed write tries again. A
    /// conflicting index is reported and tolerated, like in `ensure_indexes`.
    pub(crate) async fn ensure_unique_identifier_index(&self) -> Result<()> {
        let create = || async {
            let model = with_options(doc! {"uniqueIdentifier": 1}, |options| {
                options.name = Some("uniqueIdentifier_1".into());
                options.unique = Some(true);
                options.sparse = Some(true);
            });
            match self.records.create_index(model).await {
                Ok(_) => Ok(()),
                Err(error) if is_index_conflict(&error) => {
                    tracing::warn!(%error, "Conflicting uniqueIdentifier index on the jobs records, keeping it");
                    Ok(())
                }
                Err(error) => Err(error).internal(),
            }
        };
        self.unique_identifier_index.get_or_try_init(create).await?;
        Ok(())
    }

    async fn create_indexes(&self) {
        if let Err(error) = self.ensure_unique_identifier_index().await {
            tracing::warn!(%error, "Failed to create the jobs uniqueIdentifier index, retrying on the next keyed write");
        }
        let records = [
            index(
                doc! {"partition": 1, "jobName": 1, "priority": -1, "nextRunAt": 1},
                PARTITION_JOB_NAME_INDEX_NAME,
            ),
            index(
                doc! {"partition": 1, "priority": -1, "nextRunAt": 1},
                PARTITION_PRIORITY_INDEX_NAME,
            ),
            with_options(doc! {"jobName": 1}, |options| {
                options.name = Some("jobName_1".into());
                options.unique = Some(true);
                options.partial_filter_expression = Some(doc! {"type": "recurrent"});
            }),
            with_options(doc! {"lockId": 1}, |options| {
                options.name = Some(LOCK_ID_INDEX_NAME.into());
                options.sparse = Some(true);
            }),
            ttl_index(doc! {"expiresAt": 1}, "jobs_dogs_records_expires_at_ttl"),
        ];
        let history = [
            index(doc! {"jobName": 1, "startedAt": 1}, "jobName_1_startedAt_1"),
            index(doc! {"executionId": 1}, "executionId_1"),
            ttl_index(doc! {"expiresAt": 1}, "expiresAt_1"),
        ];
        for model in records {
            create_index(&self.records, model).await;
        }
        for model in history {
            create_index(&self.history, model).await;
        }
    }

    #[cfg(test)]
    pub(crate) fn force_sorted_update_one(mut self, enabled: bool) -> Self {
        self.sorted_update_one = Arc::new(OnceCell::new_with(Some(enabled)));
        self
    }

    /// MongoDB 8 can sort `updateOne`, which claims without returning the whole document.
    pub(crate) async fn supports_sorted_update_one(&self) -> Result<bool> {
        let supported =
            self.sorted_update_one.get_or_try_init(|| self.detect_sorted_update_one()).await?;
        Ok(*supported)
    }

    async fn detect_sorted_update_one(&self) -> Result<bool> {
        self.ensure_indexes().await;
        let hello = self.db.client().database("admin").run_command(doc! {"hello": 1}).await.internal()?;
        let wire_version = crate::record::get_number(&hello, "maxWireVersion").unwrap_or(0);
        if wire_version < SORTED_UPDATE_ONE_MIN_WIRE_VERSION {
            tracing::info!(
                "MongoDB does not support sorted updateOne; using findOneAndUpdate for jobs."
            );
            return Ok(false);
        }
        let index_names = self.records.list_index_names().await.internal()?;
        if !index_names.iter().any(|name| name == LOCK_ID_INDEX_NAME) {
            tracing::warn!(
                "MongoDB supports sorted updateOne but index \"{LOCK_ID_INDEX_NAME}\" is unavailable; using findOneAndUpdate for jobs."
            );
            return Ok(false);
        }
        tracing::info!("MongoDB supports sorted updateOne; using it for job acquisition.");
        Ok(true)
    }
}

fn index(keys: Document, name: &str) -> IndexModel {
    with_options(keys, |options| options.name = Some(name.into()))
}

fn ttl_index(keys: Document, name: &str) -> IndexModel {
    with_options(keys, |options| {
        options.name = Some(name.into());
        options.expire_after = Some(Duration::ZERO);
    })
}

fn with_options(keys: Document, configure: impl FnOnce(&mut IndexOptions)) -> IndexModel {
    let mut options = IndexOptions::default();
    configure(&mut options);
    IndexModel::builder().keys(keys).options(options).build()
}

fn is_index_conflict(error: &MongoError) -> bool {
    matches!(
        &*error.kind,
        ErrorKind::Command(command_error)
            if matches!(command_error.code, INDEX_OPTIONS_CONFLICT | INDEX_KEY_SPECS_CONFLICT)
    )
}

async fn create_index(collection: &Collection<Document>, model: IndexModel) {
    let keys = model.keys.clone();
    if let Err(error) = collection.create_index(model).await {
        tracing::warn!(%error, ?keys, collection = collection.name(), "Failed to create a jobs index");
    }
}
