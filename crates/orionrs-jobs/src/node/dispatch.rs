use std::sync::Arc;
use std::time::Duration;

use orionrs_core::node::NodeError;
use orionrs_mongo::bson::DateTime;
use serde::Deserialize;
use serde_json::json;

use super::{NodeHost, node_answered, pause_node};
use crate::definition::add;
use crate::repo::Claimed;
use crate::worker::{CapacityGuard, Shared};

/// Node times out each filter check after 5 seconds.
const FILTER_TIMEOUT: Duration = Duration::from_secs(6);

/// The answer of `jobs.execute`.
#[derive(Debug, Deserialize)]
#[serde(tag = "status", rename_all = "camelCase")]
enum ExecuteAnswer {
    /// The JS executor finished (it wrote the success, error or max tries itself).
    Finished,
    /// The execution became stale; it keeps running in Node but doesn't own the job anymore.
    Stale,
    /// Another execution owns the job now; Node didn't run it.
    LockLost,
    /// Node didn't run it and didn't touch the record (`unknownJob`).
    Rejected { reason: String },
    /// The JS executor threw.
    Failed { message: String },
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FilterAnswer {
    job_names: Vec<String>,
}

/// Runs a claimed job in Node and waits until it finishes or becomes stale.
pub(crate) async fn dispatch(
    shared: Arc<Shared>,
    node: Arc<dyn NodeHost>,
    claimed: Claimed,
    guard: CapacityGuard,
) {
    let name = &claimed.job.name;
    let job = match claimed.job.to_json() {
        Ok(job) => job,
        Err(error) => {
            tracing::error!(%error, "Unable to send the params of job \"{name}\" to Orionjs");
            return;
        }
    };
    let answer = node
        .call("jobs.execute", json!({"job": job}))
        .await
        .and_then(|answer| Ok(serde_json::from_value::<ExecuteAnswer>(answer)?));
    if answer.is_ok() {
        node_answered(&shared);
    }
    match answer {
        Ok(ExecuteAnswer::Finished | ExecuteAnswer::Stale) => {}
        Ok(ExecuteAnswer::LockLost) => {
            tracing::debug!("Orionjs did not run job \"{name}\": its lock was lost");
        }
        Ok(ExecuteAnswer::Rejected { reason }) => {
            tracing::warn!("Orionjs did not run job \"{name}\": {reason}");
            release_untouched(&shared, &claimed).await;
        }
        Ok(ExecuteAnswer::Failed { message }) => {
            tracing::error!("Unhandled error executing job \"{name}\" in Orionjs: {message}");
        }
        // The action never reached the app (not running, or still starting: 503).
        Err(NodeError::Unavailable) => {
            tracing::warn!("Orionjs is not available to run job \"{name}\"");
            pause_node(&shared);
            release_untouched(&shared, &claimed).await;
        }
        // Interrupted or failed: Node may have run it, so the lock stays and the job runs
        // again once it expires.
        Err(error) => tracing::error!(%error, "Error running job \"{name}\" in Orionjs"),
    }
    drop(guard);
}

/// Gives back a claim that never reached Node, without consuming a try. Also matches the
/// claim's `lockedUntil`, so nothing is released if the lock was refreshed meanwhile.
async fn release_untouched(shared: &Shared, claimed: &Claimed) {
    let next_run_at = add(DateTime::now(), shared.config.retry_delay());
    match shared.repo.release_claim(&claimed.job, next_run_at, Some(claimed.locked_until)).await {
        Ok(true) => tracing::debug!("Released job \"{}\"", claimed.job.name),
        Ok(false) => tracing::info!(
            "Job \"{}\" was started by Orionjs; it will run again when its lock expires",
            claimed.job.name
        ),
        Err(error) => tracing::error!(%error, "Error releasing job \"{}\"", claimed.job.name),
    }
}

/// The Node job names this host can take now (`getJobsFilter` and `canTakeJobs` in Node).
/// Any failure takes none of them on this claim.
pub(crate) async fn filter(shared: &Shared, names: Vec<String>) -> Vec<String> {
    let Some(node) = &shared.node else {
        return Vec::new();
    };
    let call = node.call("jobs.filter", json!({"jobNames": names}));
    let answer = match tokio::time::timeout(FILTER_TIMEOUT, call).await {
        Ok(Ok(answer)) => serde_json::from_value::<FilterAnswer>(answer).map_err(NodeError::from),
        Ok(Err(error)) => Err(error),
        Err(_) => {
            pause_node(shared);
            tracing::warn!(
                "Orionjs jobs filter timed out; no Orionjs jobs will be taken on this claim."
            );
            return Vec::new();
        }
    };
    match answer {
        Ok(answer) => {
            node_answered(shared);
            names.into_iter().filter(|name| answer.job_names.contains(name)).collect()
        }
        Err(error) => {
            if matches!(error, NodeError::Unavailable) {
                pause_node(shared);
            }
            tracing::warn!(%error, "Error in the Orionjs jobs filter; no Orionjs jobs will be taken on this claim.");
            Vec::new()
        }
    }
}
