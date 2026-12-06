//! Writes that belong to an execution. All of them match `{_id, lockId}`, so an execution
//! that lost its lock can't change a newer claim.

use std::time::Duration;

use orionrs_core::{Result, ResultExt};
use orionrs_mongo::bson::{Bson, DateTime, Document, doc};

use super::JobsRepo;
use crate::definition::add;
use crate::record::{JobToRun, js_number};

fn unlock() -> Document {
    doc! {"lockId": "", "lockedUntil": "", "claimWasStale": ""}
}

/// One execution in `orionjs.jobs_dogs_history`.
pub(crate) struct HistoryEntry<'a> {
    pub job: &'a JobToRun,
    pub started_at: DateTime,
    pub status: &'static str,
    pub error_message: Option<String>,
    pub result: Bson,
    pub keep_for: Duration,
}

impl JobsRepo {
    pub(crate) async fn update_lock_time(
        &self,
        job_id: &str,
        lock_id: &str,
        lock_time: Duration,
    ) -> Result<bool> {
        let locked_until = add(DateTime::now(), lock_time);
        let result = self
            .records
            .update_one(
                doc! {"_id": job_id, "lockId": lock_id},
                doc! {"$set": {"lockedUntil": locked_until}},
            )
            .await.internal()?;
        Ok(result.matched_count > 0)
    }

    pub(crate) async fn set_priority(
        &self,
        job_id: &str,
        lock_id: &str,
        priority: i32,
    ) -> Result<bool> {
        let result = self
            .records
            .update_one(
                doc! {"_id": job_id, "lockId": lock_id},
                doc! {"$set": {"priority": priority}},
            )
            .await.internal()?;
        Ok(result.matched_count > 0)
    }

    pub(crate) async fn schedule_next_run(
        &self,
        job: &JobToRun,
        next_run_at: DateTime,
        reset_tries: bool,
        priority: i32,
    ) -> Result<bool> {
        let mut set = doc! {"nextRunAt": next_run_at, "priority": priority};
        if reset_tries {
            set.insert("tries", 0);
        }
        let result = self
            .records
            .update_one(
                doc! {"_id": &job.job_id, "lockId": &job.lock_id},
                doc! {"$set": set, "$unset": unlock()},
            )
            .await.internal()?;
        Ok(result.matched_count > 0)
    }

    /// Gives back a claim that never ran, without consuming a try. With `locked_until`, only if
    /// nobody refreshed the lock since the claim (so it was never started).
    pub(crate) async fn release_claim(
        &self,
        job: &JobToRun,
        next_run_at: DateTime,
        locked_until: Option<DateTime>,
    ) -> Result<bool> {
        let mut filter = doc! {"_id": &job.job_id, "lockId": &job.lock_id, "tries": {"$gte": 1}};
        if let Some(locked_until) = locked_until {
            filter.insert("lockedUntil", locked_until);
        }
        let update =
            doc! {"$set": {"nextRunAt": next_run_at}, "$inc": {"tries": -1}, "$unset": unlock()};
        Ok(self.records.update_one(filter, update).await.internal()?.matched_count > 0)
    }

    pub(crate) async fn delete_event_job(&self, job: &JobToRun) -> Result<bool> {
        let result = self
            .records
            .delete_one(doc! {"_id": &job.job_id, "type": "event", "lockId": &job.lock_id})
            .await.internal()?;
        Ok(result.deleted_count > 0)
    }

    /// The job stays, is not claimed anymore, and MongoDB deletes it after `retention`.
    pub(crate) async fn mark_max_tries_reached(
        &self,
        job: &JobToRun,
        retention: Option<Duration>,
    ) -> Result<bool> {
        let now = DateTime::now();
        let mut set = doc! {"status": "maxTriesReached", "maxTriesReachedAt": now};
        let mut unset = unlock();
        match retention {
            Some(retention) => {
                set.insert("expiresAt", add(now, retention));
            }
            None => {
                unset.insert("expiresAt", "");
            }
        }
        let result = self
            .records
            .update_one(
                doc! {"_id": &job.job_id, "type": "event", "lockId": &job.lock_id},
                doc! {"$set": set, "$unset": unset},
            )
            .await.internal()?;
        Ok(result.matched_count > 0)
    }

    /// Upserts by `executionId`; the first status written wins, like dogs.
    pub(crate) async fn save_execution(&self, entry: HistoryEntry<'_>) -> Result<()> {
        let ended_at = DateTime::now();
        let job = entry.job;
        let mut set = doc! {
            "jobId": &job.job_id,
            "executionId": &job.execution_id,
            "jobName": &job.name,
            "type": job.job_type.as_str(),
            "priority": job.priority,
            "tries": js_number(i64::from(job.tries)),
            "startedAt": entry.started_at,
            "endedAt": ended_at,
            "duration": js_number(ended_at.timestamp_millis() - entry.started_at.timestamp_millis()),
            "expiresAt": add(ended_at, entry.keep_for),
            "errorMessage": entry.error_message.map_or(Bson::Null, Bson::String),
            "result": entry.result,
        };
        if let Some(unique_identifier) = &job.unique_identifier {
            set.insert("uniqueIdentifier", unique_identifier);
        }
        if let Some(params) = &job.params {
            set.insert("params", params.clone());
        }
        let set_on_insert = doc! {"_id": uuid::Uuid::now_v7().to_string(), "status": entry.status};
        self.history
            .update_one(
                doc! {"executionId": &job.execution_id},
                doc! {"$setOnInsert": set_on_insert, "$set": set},
            )
            .upsert(true)
            .await.internal()?;
        Ok(())
    }
}
