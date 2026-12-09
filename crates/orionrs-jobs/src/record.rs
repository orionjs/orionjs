use std::time::Duration;

use orionrs_mongo::bson::{Bson, DateTime, Document, doc};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum JobType {
    Recurrent,
    Event,
}

impl JobType {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Recurrent => "recurrent",
            Self::Event => "event",
        }
    }

    pub(crate) fn parse(value: &str) -> Option<Self> {
        match value {
            "recurrent" => Some(Self::Recurrent),
            "event" => Some(Self::Event),
            _ => None,
        }
    }
}

/// A claimed job, the same as `JobToRun` in dogs.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct JobToRun {
    pub job_id: String,
    /// Also the `lockId` that fences every write of this execution.
    pub execution_id: String,
    pub lock_id: String,
    pub name: String,
    pub job_type: JobType,
    /// `None` when the record has no `params` field (recurrent jobs); `Some(Null)` for events
    /// scheduled without params, which store `null`.
    pub params: Option<Bson>,
    /// When this execution was scheduled to run (`nextRunAt` when it was claimed; `runAfter`
    /// in `@orion-js/jobs` v2), to compute the next run or a retry from it instead of from now.
    pub next_run_at: DateTime,
    /// Includes this execution.
    pub tries: u32,
    pub lock_time: Duration,
    pub priority: i32,
    pub unique_identifier: Option<String>,
    /// The previous execution lost its lock without finishing.
    pub was_stale: bool,
}

/// Reads a JS number, which can be stored as int32, int64 or double.
pub(crate) fn get_number(document: &Document, key: &str) -> Option<i64> {
    match document.get(key)? {
        Bson::Int32(value) => Some(i64::from(*value)),
        Bson::Int64(value) => Some(*value),
        #[expect(
            clippy::cast_possible_truncation,
            reason = "JS integers stored as doubles; `as` drops any fraction and saturates"
        )]
        Bson::Double(value) if value.is_finite() => Some(*value as i64),
        _ => None,
    }
}

/// How the JS driver stores a number: int32 when it fits, otherwise a double.
pub(crate) fn js_number(value: i64) -> Bson {
    match i32::try_from(value) {
        Ok(value) => Bson::Int32(value),
        #[expect(clippy::cast_precision_loss, reason = "a JS number is a double, like the JS driver stores it")]
        Err(_) => Bson::Double(value as f64),
    }
}

/// An int32 field read from a JS number, saturating values out of range.
pub(crate) fn saturating_i32(value: i64) -> i32 {
    i32::try_from(value).unwrap_or(if value < 0 { i32::MIN } else { i32::MAX })
}
