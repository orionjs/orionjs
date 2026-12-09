//! Records created outside executions: recurrent records on startup and scheduled events,
//! with the same shape as `JobsRepo.ensureJobRecord` / `scheduleJob(s)` in dogs.

use orionrs_core::{Result, ResultExt};
use orionrs_mongo::bson::{Bson, DateTime, Document, doc};
use orionrs_mongo::mongodb::error::{Error as MongoError, ErrorKind, WriteFailure};

use super::JobsRepo;
use crate::record::saturating_i32;

const DUPLICATE_KEY: i32 = 11000;

/// A new event job record.
pub(crate) struct EventRecord {
    pub name: String,
    pub params: Bson,
    pub next_run_at: DateTime,
    pub priority: i32,
    pub unique_identifier: Option<String>,
    pub partition: u32,
}

impl EventRecord {
    fn into_document(self) -> Document {
        let mut record = doc! {
            "_id": uuid::Uuid::now_v7().to_string(),
            "jobName": self.name,
            "type": "event",
            "priority": self.priority,
            "nextRunAt": self.next_run_at,
            "partition": saturating_i32(i64::from(self.partition)),
            "params": self.params,
        };
        if let Some(unique_identifier) = self.unique_identifier {
            record.insert("uniqueIdentifier", unique_identifier);
        }
        record
    }
}

/// Counts of `insert_events`, like `ScheduleJobsResult` in dogs.
#[derive(Debug, Default)]
pub(crate) struct InsertCounts {
    pub inserted: usize,
    pub skipped: usize,
    pub errors: Vec<(usize, String)>,
}

impl JobsRepo {
    pub(crate) async fn ensure_recurrent_record(
        &self,
        name: &str,
        priority: i32,
        partition: u32,
    ) -> Result<()> {
        let update = doc! {
            "$set": {"type": "recurrent", "priority": priority},
            "$unset": {"status": ""},
            "$setOnInsert": {
                "_id": uuid::Uuid::now_v7().to_string(),
                "nextRunAt": DateTime::now(),
                "partition": saturating_i32(i64::from(partition)),
            },
        };
        let result = self.records.update_one(doc! {"jobName": name}, update).upsert(true).await.internal()?;
        if result.upserted_id.is_some() {
            tracing::debug!("Created job record for \"{name}\"");
        }
        Ok(())
    }

    /// `false` if an event with the same `uniqueIdentifier` already exists.
    pub(crate) async fn insert_event(&self, record: EventRecord) -> Result<bool> {
        self.ensure_indexes().await;
        // Skipping duplicates relies on the unique index on uniqueIdentifier.
        if record.unique_identifier.is_some() {
            self.ensure_unique_identifier_index().await?;
        }
        let name = record.name.clone();
        let unique_identifier = record.unique_identifier.clone();
        match self.records.insert_one(record.into_document()).await {
            Ok(_) => Ok(true),
            Err(error) if unique_identifier.is_some() && is_duplicate_key(&error) => {
                tracing::info!(
                    "Job \"{name}\" with identifier \"{}\" already exists",
                    unique_identifier.unwrap_or_default()
                );
                Ok(false)
            }
            Err(error) => Err(error).internal(),
        }
    }

    /// Events without `uniqueIdentifier` are inserted, the others upserted by it, so existing
    /// ones are skipped.
    pub(crate) async fn insert_events(&self, records: Vec<EventRecord>) -> InsertCounts {
        self.ensure_indexes().await;
        let mut counts = InsertCounts::default();
        let mut inserts = Vec::new();
        let mut index_error = None;
        if records.iter().any(|record| record.unique_identifier.is_some()) {
            index_error = self.ensure_unique_identifier_index().await.err().map(|error| error.to_string());
        }
        for (index, record) in records.into_iter().enumerate() {
            let Some(unique_identifier) = record.unique_identifier.clone() else {
                inserts.push((index, record.into_document()));
                continue;
            };
            if let Some(error) = &index_error {
                counts.errors.push((index, error.clone()));
                continue;
            }
            let upsert = self
                .records
                .update_one(
                    doc! {"uniqueIdentifier": unique_identifier},
                    doc! {"$setOnInsert": record.into_document()},
                )
                .upsert(true)
                .await;
            match upsert {
                Ok(result) if result.upserted_id.is_some() => counts.inserted += 1,
                Ok(_) => counts.skipped += 1,
                Err(error) if is_duplicate_key(&error) => counts.skipped += 1,
                Err(error) => counts.errors.push((index, error.to_string())),
            }
        }
        if inserts.is_empty() {
            return counts;
        }

        let (indexes, documents): (Vec<_>, Vec<_>) = inserts.into_iter().unzip();
        match self.records.insert_many(documents).ordered(false).await {
            Ok(result) => counts.inserted += result.inserted_ids.len(),
            Err(error) => match *error.kind {
                ErrorKind::InsertMany(failure) => {
                    let write_errors = failure.write_errors.unwrap_or_default();
                    counts.inserted += indexes.len() - write_errors.len();
                    for write_error in write_errors {
                        counts.errors.push((indexes[write_error.index], write_error.message));
                    }
                }
                _ => counts
                    .errors
                    .extend(indexes.into_iter().map(|index| (index, error.to_string()))),
            },
        }
        counts
    }

    /// Moves an event that is waiting (not locked and not `maxTriesReached`) to `at`, only if
    /// that is earlier than its `nextRunAt`. The filter is the whole check, so it can't race a
    /// claim. The not-locked condition is the one of `acquisition_selector`.
    pub(crate) async fn advance_pending(
        &self,
        name: &str,
        unique_identifier: &str,
        at: DateTime,
    ) -> Result<bool> {
        let filter = doc! {
            "jobName": name,
            "uniqueIdentifier": unique_identifier,
            "type": "event",
            "status": {"$ne": "maxTriesReached"},
            "nextRunAt": {"$gt": at},
            "$or": [{"lockedUntil": {"$exists": false}}, {"lockedUntil": {"$lte": DateTime::now()}}],
        };
        let result = self.records.update_one(filter, doc! {"$set": {"nextRunAt": at}}).await.internal()?;
        Ok(result.matched_count > 0)
    }

    /// Deletes the pending event of `name` with `unique_identifier`: not running (unlocked, or
    /// its lock expired) and not `maxTriesReached`.
    pub(crate) async fn cancel_pending(&self, name: &str, unique_identifier: &str) -> Result<bool> {
        let filter = doc! {
            "jobName": name,
            "uniqueIdentifier": unique_identifier,
            "type": "event",
            "status": {"$ne": "maxTriesReached"},
            "$or": [{"lockedUntil": {"$exists": false}}, {"lockedUntil": {"$lte": DateTime::now()}}],
        };
        Ok(self.records.delete_one(filter).await.internal()?.deleted_count > 0)
    }

    /// Deletes an event that reached its max tries, so its `uniqueIdentifier` can be scheduled
    /// again.
    pub(crate) async fn remove_exhausted(&self, name: &str, unique_identifier: &str) -> Result<bool> {
        let filter = doc! {
            "jobName": name,
            "uniqueIdentifier": unique_identifier,
            "type": "event",
            "status": "maxTriesReached",
        };
        Ok(self.records.delete_one(filter).await.internal()?.deleted_count > 0)
    }
}

fn is_duplicate_key(error: &MongoError) -> bool {
    match &*error.kind {
        ErrorKind::Write(WriteFailure::WriteError(write_error)) => {
            write_error.code == DUPLICATE_KEY
        }
        ErrorKind::Command(command_error) => command_error.code == DUPLICATE_KEY,
        _ => false,
    }
}
