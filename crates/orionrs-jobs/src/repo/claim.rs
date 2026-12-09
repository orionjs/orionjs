use std::time::Duration;

use orionrs_core::{Error, Result, ResultExt};
use orionrs_mongo::bson::{Bson, DateTime, Document, doc};
use orionrs_mongo::mongodb::options::{Hint, ReturnDocument};

use super::JobsRepo;
use crate::definition::add;
use crate::record::{JobToRun, JobType, get_number, saturating_i32};

/// The two acquisition indexes dogs chooses from (see its SCHEDULER.md).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AcquisitionHint {
    ByJobName,
    GlobalPriority,
}

impl AcquisitionHint {
    pub(crate) fn keys(self) -> Document {
        match self {
            Self::ByJobName => doc! {"partition": 1, "jobName": 1, "priority": -1, "nextRunAt": 1},
            Self::GlobalPriority => doc! {"partition": 1, "priority": -1, "nextRunAt": 1},
        }
    }

    pub(crate) fn other(self) -> Self {
        match self {
            Self::ByJobName => Self::GlobalPriority,
            Self::GlobalPriority => Self::ByJobName,
        }
    }
}

/// A claimed job and the `lockedUntil` the claim wrote. While the record still has that
/// `lockedUntil`, nobody started running it.
#[derive(Clone, Debug)]
pub(crate) struct Claimed {
    pub job: JobToRun,
    pub locked_until: DateTime,
}

pub(crate) fn acquisition_sort() -> Document {
    doc! {"priority": -1, "nextRunAt": 1}
}

pub(crate) fn acquisition_selector(
    job_names: &[String],
    now: DateTime,
    partition: u32,
) -> Document {
    // Records written without a partition (dogs before 4.6.5) are claimed in partition 0 instead
    // of waiting for the reconciler. null matches a missing field, and MongoDB merges both index
    // ranges in sort order.
    let partition = match partition {
        0 => Bson::Document(doc! {"$in": [0, Bson::Null]}),
        partition => Bson::Int32(saturating_i32(i64::from(partition))),
    };
    doc! {
        "partition": partition,
        "jobName": {"$in": job_names},
        "nextRunAt": {"$lte": now},
        "$and": [
            {"$or": [{"lockedUntil": {"$exists": false}}, {"lockedUntil": {"$lte": now}}]},
            // Event jobs that reached max tries are kept but not run. Recurrent jobs keep running
            // even if old records still have this status.
            {"$or": [{"type": {"$ne": "event"}}, {"status": {"$ne": "maxTriesReached"}}]},
        ],
    }
}

impl JobsRepo {
    /// Atomically locks the next runnable job of `job_names` in `partition`, highest priority
    /// first. Every claim increments `tries` and writes a new `lockId`.
    pub(crate) async fn claim(
        &self,
        job_names: &[String],
        lock_time: Duration,
        hint: AcquisitionHint,
        partition: u32,
    ) -> Result<Option<Claimed>> {
        let execution_id = orionrs_mongo::random_id();
        let now = DateTime::now();
        let locked_until = add(now, lock_time);
        let selector = acquisition_selector(job_names, now, partition);

        let (record, tries, was_stale) = if self.supports_sorted_update_one().await? {
            let set = doc! {
                "lockId": {"$literal": &execution_id},
                "lockedUntil": {"$literal": locked_until},
                "lastRunAt": {"$literal": now},
                "tries": {"$add": [{"$ifNull": ["$tries", 0]}, 1]},
                "claimWasStale": {"$eq": [{"$type": "$lockedUntil"}, "date"]},
            };
            let result = self
                .records
                .update_one(selector, vec![doc! {"$set": set}])
                .hint(Hint::Keys(hint.keys()))
                .sort(acquisition_sort())
                .await.internal()?;
            if result.matched_count == 0 {
                return Ok(None);
            }
            let Some(record) = self.records.find_one(doc! {"lockId": &execution_id}).await.internal()? else {
                return Ok(None);
            };
            let tries = get_number(&record, "tries").unwrap_or(0);
            let was_stale = record.get_bool("claimWasStale").unwrap_or(false);
            (record, tries, was_stale)
        } else {
            let update = doc! {
                "$set": {"lockId": &execution_id, "lockedUntil": locked_until, "lastRunAt": now},
                "$inc": {"tries": 1},
            };
            let Some(record) = self
                .records
                .find_one_and_update(selector, update)
                .hint(Hint::Keys(hint.keys()))
                .sort(acquisition_sort())
                .return_document(ReturnDocument::Before)
                .await.internal()?
            else {
                return Ok(None);
            };
            let tries = get_number(&record, "tries").unwrap_or(0) + 1;
            let was_stale = matches!(record.get("lockedUntil"), Some(Bson::DateTime(_)));
            (record, tries, was_stale)
        };

        let job = to_job_to_run(&record, execution_id, lock_time, tries, was_stale)?;
        if was_stale {
            tracing::info!("Running job \"{}\" that was staled", job.name);
        }
        Ok(Some(Claimed { job, locked_until }))
    }
}

fn to_job_to_run(
    record: &Document,
    execution_id: String,
    lock_time: Duration,
    tries: i64,
    was_stale: bool,
) -> Result<JobToRun> {
    let job_id = match record.get("_id") {
        Some(Bson::String(id)) => id.clone(),
        other => {
            return Err(Error::internal(format!("Unexpected job record id {other:?}")));
        }
    };
    let job_type = record
        .get_str("type")
        .ok()
        .and_then(JobType::parse)
        .ok_or_else(|| Error::internal(format!("Job record \"{job_id}\" has no valid type")))?;
    Ok(JobToRun {
        job_id,
        lock_id: execution_id.clone(),
        execution_id,
        name: record.get_str("jobName").unwrap_or_default().to_string(),
        job_type,
        params: record.get("params").cloned(),
        // Claimed records always have one: they are claimed once it is due.
        next_run_at: record.get_datetime("nextRunAt").copied().unwrap_or_else(|_| DateTime::now()),
        tries: u32::try_from(tries.max(0)).unwrap_or(u32::MAX),
        lock_time,
        priority: saturating_i32(get_number(record, "priority").unwrap_or(0)),
        unique_identifier: record.get_str("uniqueIdentifier").ok().map(String::from),
        was_stale,
    })
}
