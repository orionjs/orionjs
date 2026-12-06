use std::time::Duration;

use orionrs_core::{Error, Result, ResultExt};
use orionrs_mongo::bson::{Bson, DateTime, Document, doc};
use orionrs_mongo::mongodb::options::{ReadPreference, SelectionCriteria};
use rand::Rng;

use super::claim::{AcquisitionHint, acquisition_selector, acquisition_sort};
use super::{JobsRepo, RECORDS_COLLECTION};
use crate::definition::saturating_millis;
use crate::record::saturating_i32;

impl JobsRepo {
    /// Applies the retention to the `maxTriesReached` events of `job_names`, anchored on when
    /// they reached their max tries (or their last run for older records).
    pub(crate) async fn ensure_max_tries_reached_retention(
        &self,
        job_names: &[String],
        retention: Option<Duration>,
    ) -> Result<()> {
        if job_names.is_empty() {
            return Ok(());
        }
        let selector =
            doc! {"type": "event", "status": "maxTriesReached", "jobName": {"$in": job_names}};
        let Some(retention) = retention else {
            self.records.update_many(selector, doc! {"$unset": {"expiresAt": ""}}).await.internal()?;
            return Ok(());
        };
        let anchor =
            doc! {"$ifNull": ["$maxTriesReachedAt", {"$ifNull": ["$lastRunAt", DateTime::now()]}]};
        let pipeline = vec![doc! {
            "$set": {
                "maxTriesReachedAt": anchor.clone(),
                "expiresAt": {"$add": [anchor, saturating_millis(retention)]},
            },
        }];
        self.records.update_many(selector, pipeline).await.internal()?;
        Ok(())
    }

    /// Moves runnable records with a missing or out of range partition to a random valid one.
    /// Compare-and-set, so it never moves a record that was just claimed.
    pub(crate) async fn reconcile_partitions(
        &self,
        job_names: &[String],
        n_partitions: u32,
        batch_size: u64,
    ) -> Result<u64> {
        if job_names.is_empty() {
            return Ok(0);
        }
        self.ensure_indexes().await;
        let conditions = || {
            let now = DateTime::now();
            vec![
                Bson::Document(doc! {"$or": [
                    {"partition": {"$exists": false}},
                    {"partition": {"$lt": 0}},
                    {"partition": {"$gte": saturating_i32(i64::from(n_partitions))}},
                ]}),
                Bson::Document(
                    doc! {"$or": [{"lockedUntil": {"$exists": false}}, {"lockedUntil": {"$lte": now}}]},
                ),
                Bson::Document(
                    doc! {"$or": [{"type": {"$ne": "event"}}, {"status": {"$ne": "maxTriesReached"}}]},
                ),
            ]
        };

        let mut cursor = self
            .records
            .find(doc! {"jobName": {"$in": job_names}, "$and": conditions()})
            .projection(doc! {"_id": 1})
            .limit(i64::try_from(batch_size).unwrap_or(i64::MAX))
            .await.internal()?;
        let mut ids = Vec::new();
        while cursor.advance().await.internal()? {
            if let Some(id) = cursor.current().get("_id").internal()? {
                ids.push(Bson::try_from(id).internal()?);
            }
        }

        let mut modified = 0;
        for id in ids {
            let partition = saturating_i32(i64::from(rand::rng().random_range(0..n_partitions)));
            let result = self
                .records
                .update_one(
                    doc! {"_id": id, "$and": conditions()},
                    doc! {"$set": {"partition": partition}},
                )
                .await.internal()?;
            modified += result.modified_count;
        }
        Ok(modified)
    }

    /// `executionTimeMillis` of the claim query with `hint`, for the adaptive hint probe.
    pub(crate) async fn acquisition_execution_time(
        &self,
        job_names: &[String],
        hint: AcquisitionHint,
        partition: u32,
    ) -> Result<f64> {
        // The hints are the partition indexes, which a database dogs set up before 4.6.5 lacks
        // until they are created.
        self.ensure_indexes().await;
        let command = doc! {
            "explain": {
                "find": RECORDS_COLLECTION,
                "filter": acquisition_selector(job_names, DateTime::now(), partition),
                "sort": acquisition_sort(),
                "hint": hint.keys(),
                "limit": 1,
                "maxTimeMS": 1000,
            },
            "verbosity": "executionStats",
        };
        let explain: Document = self
            .db
            .run_command(command)
            .selection_criteria(SelectionCriteria::ReadPreference(ReadPreference::Primary))
            .await.internal()?;
        let stats = explain.get_document("executionStats").ok();
        match stats.and_then(|stats| stats.get("executionTimeMillis")) {
            Some(Bson::Int32(value)) => Ok(f64::from(*value)),
            #[expect(clippy::cast_precision_loss, reason = "execution times are far below 2^52 ms")]
            Some(Bson::Int64(value)) => Ok(*value as f64),
            Some(Bson::Double(value)) if value.is_finite() => Ok(*value),
            _ => Err(Error::internal(format!(
                "Explain for acquisition hint {hint:?} returned no execution time"
            ))),
        }
    }
}
