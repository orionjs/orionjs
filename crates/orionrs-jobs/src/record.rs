use std::time::Duration;

use base64::prelude::{BASE64_STANDARD, Engine};
use orionrs_mongo::bson::{self, Bson, Document, doc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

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
    /// Includes this execution.
    pub tries: u32,
    pub lock_time: Duration,
    pub priority: i32,
    pub unique_identifier: Option<String>,
    /// The previous execution lost its lock without finishing.
    pub was_stale: bool,
}

impl JobToRun {
    /// The JSON that Node's `jobs.execute` receives. `paramsBson` is the base64 BSON of
    /// `{params}`, which Node reads with `BSON.deserialize` like the driver reads documents, so
    /// params arrive exactly as stored (dates, int64, `$` keys).
    pub(crate) fn to_json(&self) -> Result<Value, bson::ser::Error> {
        // Without params the key is left out, so JS gets `undefined` like in v4.
        let mut wrapper = doc! {};
        if let Some(params) = &self.params {
            wrapper.insert("params", params.clone());
        }
        let params = bson::to_vec(&wrapper)?;
        let mut job = json!({
            "jobId": self.job_id,
            "executionId": self.execution_id,
            "lockId": self.lock_id,
            "name": self.name,
            "type": self.job_type.as_str(),
            "paramsBson": BASE64_STANDARD.encode(params),
            "tries": self.tries,
            "lockTime": self.lock_time.as_millis() as u64,
            "priority": self.priority,
            "wasStale": self.was_stale,
        });
        if let Some(unique_identifier) = &self.unique_identifier {
            job["uniqueIdentifier"] = json!(unique_identifier);
        }
        Ok(job)
    }
}

/// Reads a JS number, which can be stored as int32, int64 or double.
pub(crate) fn get_number(document: &Document, key: &str) -> Option<i64> {
    match document.get(key)? {
        Bson::Int32(value) => Some(i64::from(*value)),
        Bson::Int64(value) => Some(*value),
        Bson::Double(value) if value.is_finite() => Some(*value as i64),
        _ => None,
    }
}

/// How the JS driver stores a number: int32 when it fits, otherwise a double.
pub(crate) fn js_number(value: i64) -> Bson {
    match i32::try_from(value) {
        Ok(value) => Bson::Int32(value),
        Err(_) => Bson::Double(value as f64),
    }
}
