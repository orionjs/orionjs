//! Node dispatch against a fake app that answers `jobs.execute` and `jobs.filter` like
//! `HostWorkerService` in dogs.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::prelude::{BASE64_STANDARD, Engine};
use orionrs_core::node::{Manifest, NodeError};
use orionrs_mongo::bson::{Bson, DateTime, Document, doc};
use orionrs_mongo::mongodb::{Collection, Database};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::watch;

use super::NodeHost;
use crate::definition::{BoxFuture, add};
use crate::test_support::{find_one, test_db, wait_until};
use crate::{EventJob, Job, Jobs, JobsConfig, ScheduleOptions};

type Execute = Arc<dyn Fn(Value) -> BoxFuture<Result<Value, NodeError>> + Send + Sync>;

struct FakeNode {
    manifest: watch::Sender<Option<Arc<Manifest>>>,
    execute: Execute,
    allowed: Option<Vec<String>>,
    calls: Mutex<Vec<(String, Value)>>,
}

impl NodeHost for FakeNode {
    fn manifest(&self) -> watch::Receiver<Option<Arc<Manifest>>> {
        self.manifest.subscribe()
    }

    fn call(&self, action: &'static str, body: Value) -> BoxFuture<Result<Value, NodeError>> {
        self.calls.lock().unwrap().push((action.to_string(), body.clone()));
        match action {
            "jobs.execute" => (self.execute)(body),
            "jobs.filter" => {
                let allowed = self.allowed.clone().unwrap_or_default();
                Box::pin(async move { Ok(json!({"jobNames": allowed})) })
            }
            _ => Box::pin(async { Err(NodeError::Unavailable) }),
        }
    }
}

impl FakeNode {
    fn new(manifest: Option<Value>, execute: Execute) -> Arc<Self> {
        Arc::new(Self {
            manifest: watch::channel(manifest.map(|manifest| to_manifest(&manifest))).0,
            execute,
            allowed: None,
            calls: Mutex::default(),
        })
    }

    fn calls(&self, action: &str) -> Vec<Value> {
        let calls = self.calls.lock().unwrap();
        calls.iter().filter(|(name, _)| name == action).map(|(_, body)| body.clone()).collect()
    }
}

fn to_manifest(jobs: &Value) -> Arc<Manifest> {
    let manifest = json!({"instanceId": "node-1", "version": 1, "services": {"jobs": jobs}});
    Arc::new(serde_json::from_value(manifest).unwrap())
}

/// One `startWorkers` call (group 0) unless a job says otherwise.
fn jobs_manifest(workers_count: usize, mut jobs: Value) -> Value {
    for job in jobs.as_object_mut().unwrap().values_mut() {
        job.as_object_mut().unwrap().entry("workersGroup").or_insert(json!(0));
    }
    json!({
        "config": {"workersGroups": [workers_count], "nPartitions": 1, "hasJobsFilter": false},
        "jobs": jobs,
    })
}

fn records(db: &Database) -> Collection<Document> {
    db.collection(crate::repo::RECORDS_COLLECTION)
}

/// Runs the job like the JS executor: refresh the lock, wait, then delete the event.
fn js_executor(
    db: &Database,
    duration: Duration,
    running: Arc<AtomicUsize>,
    max: Arc<AtomicUsize>,
) -> Execute {
    let records = records(db);
    Arc::new(move |body| {
        let (records, running, max) = (records.clone(), running.clone(), max.clone());
        Box::pin(async move {
            let job = &body["job"];
            let filter = doc! {"_id": job["jobId"].as_str().unwrap(), "lockId": job["lockId"].as_str().unwrap()};
            let refresh =
                doc! {"$set": {"lockedUntil": add(DateTime::now(), Duration::from_secs(45))}};
            records.update_one(filter.clone(), refresh).await.unwrap();
            let now = running.fetch_add(1, Ordering::SeqCst) + 1;
            max.fetch_max(now, Ordering::SeqCst);
            tokio::time::sleep(duration).await;
            running.fetch_sub(1, Ordering::SeqCst);
            records.delete_one(filter).await.unwrap();
            Ok(json!({"status": "finished"}))
        })
    })
}

fn fast_jobs(db: &Database) -> Jobs {
    Jobs::new(db.clone())
        .with_config(JobsConfig { poll_interval: Duration::from_millis(20), ..Default::default() })
}

fn counters() -> (Arc<AtomicUsize>, Arc<AtomicUsize>) {
    (Arc::default(), Arc::default())
}

#[tokio::test]
async fn dispatches_node_jobs_with_extended_json_params() {
    let db = test_db("node_dispatch").await;
    let (running, max) = counters();
    let manifest = jobs_manifest(4, json!({"nodeJob": {"type": "event"}}));
    let node = FakeNode::new(Some(manifest), js_executor(&db, Duration::ZERO, running, max));
    let jobs = fast_jobs(&db);
    let scheduler = jobs.scheduler();
    let at = DateTime::from_millis(1_735_689_600_123);
    let params = doc! {"at": at, "count": 2, "ratio": 1.5, "big": 9_007_199_254_740_993_i64, "price": {"$literal": 1}};

    let handle = jobs.start_with(Some(node.clone()));
    scheduler
        .schedule_named("nodeJob", params.clone(), ScheduleOptions::new().unique_identifier("n1"))
        .await
        .unwrap();
    wait_until(async || find_one(&db, doc! {"jobName": "nodeJob"}).await.is_none()).await;
    handle.stop().await;

    let calls = node.calls("jobs.execute");
    assert_eq!(calls.len(), 1);
    let job = &calls[0]["job"];
    assert_eq!(job["name"], "nodeJob");
    assert_eq!(job["type"], "event");
    assert_eq!(job["tries"], 1);
    assert_eq!(job["priority"], 100);
    assert_eq!(job["uniqueIdentifier"], "n1");
    assert_eq!(job["wasStale"], false);
    assert_eq!(job["lockId"], job["executionId"]);
    let bytes = BASE64_STANDARD.decode(job["paramsBson"].as_str().unwrap()).unwrap();
    let sent = orionrs_mongo::bson::from_slice::<Document>(&bytes).unwrap();
    assert_eq!(sent.get_document("params").unwrap(), &params);
    db.drop().await.unwrap();
}

#[derive(Serialize, Deserialize)]
struct Shared {}

impl Job for Shared {
    const NAME: &'static str = "shared";
}

#[tokio::test]
async fn rust_jobs_win_over_node_jobs_with_the_same_name() {
    let db = test_db("node_rust_wins").await;
    let (running, max) = counters();
    let manifest = jobs_manifest(4, json!({"shared": {"type": "event"}}));
    let node = FakeNode::new(Some(manifest), js_executor(&db, Duration::ZERO, running, max));
    let runs = Arc::new(AtomicUsize::new(0));
    let rust_runs = runs.clone();
    let shared = EventJob::new(move |_: Shared, _| {
        let runs = rust_runs.clone();
        async move { Ok(runs.fetch_add(1, Ordering::SeqCst)) }
    });
    let jobs = fast_jobs(&db).job(shared);
    let scheduler = jobs.scheduler();

    let handle = jobs.start_with(Some(node.clone()));
    scheduler.schedule(&Shared {}, ScheduleOptions::new()).await.unwrap();
    wait_until(async || runs.load(Ordering::SeqCst) == 1).await;
    handle.stop().await;

    assert!(node.calls("jobs.execute").is_empty());
    db.drop().await.unwrap();
}

/// Two pools of one host: the first runs the app's jobs, but not one the second runs in Rust.
#[tokio::test]
async fn node_jobs_skip_the_rust_jobs_of_other_pools() {
    let db = test_db("node_other_pools").await;
    let (running, max) = counters();
    let manifest = jobs_manifest(4, json!({"shared": {"type": "event"}}));
    let node = FakeNode::new(Some(manifest), js_executor(&db, Duration::ZERO, running, max));
    let runs = Arc::new(AtomicUsize::new(0));
    let rust_runs = runs.clone();
    let shared = EventJob::new(move |_: Shared, _| {
        let runs = rust_runs.clone();
        async move { Ok(runs.fetch_add(1, Ordering::SeqCst)) }
    });
    let other_pool = fast_jobs(&db).job(shared);
    let first_pool = fast_jobs(&db).runs_elsewhere(other_pool.job_names());
    let scheduler = other_pool.scheduler();

    let first = first_pool.start_with(Some(node.clone()));
    let other = other_pool.start_with(None);
    scheduler.schedule(&Shared {}, ScheduleOptions::new()).await.unwrap();
    wait_until(async || runs.load(Ordering::SeqCst) == 1).await;
    first.stop().await;
    other.stop().await;

    assert!(node.calls("jobs.execute").is_empty());
    db.drop().await.unwrap();
}

#[tokio::test]
async fn node_jobs_use_the_node_capacity() {
    let db = test_db("node_capacity").await;
    let (running, max) = counters();
    let manifest = jobs_manifest(
        4,
        json!({
            "limited": {"type": "event", "maxParallelExecutionsPerServer": 1},
            "free": {"type": "event"},
        }),
    );
    let executor = js_executor(&db, Duration::from_millis(100), running.clone(), max.clone());
    let node = FakeNode::new(Some(manifest), executor);
    let jobs = fast_jobs(&db);
    let scheduler = jobs.scheduler();
    for _ in 0..3 {
        scheduler.schedule_named("limited", (), ScheduleOptions::new()).await.unwrap();
    }

    let handle = jobs.start_with(Some(node.clone()));
    wait_until(async || records(&db).count_documents(doc! {}).await.unwrap() == 0).await;
    handle.stop().await;
    assert_eq!(max.load(Ordering::SeqCst), 1);

    let manifest = jobs_manifest(2, json!({"free": {"type": "event"}}));
    let node = FakeNode::new(
        Some(manifest),
        js_executor(&db, Duration::from_millis(100), running, max.clone()),
    );
    max.store(0, Ordering::SeqCst);
    for _ in 0..5 {
        scheduler.schedule_named("free", (), ScheduleOptions::new()).await.unwrap();
    }
    let handle = fast_jobs(&db).start_with(Some(node));
    wait_until(async || records(&db).count_documents(doc! {}).await.unwrap() == 0).await;
    handle.stop().await;
    assert_eq!(max.load(Ordering::SeqCst), 2);
    db.drop().await.unwrap();
}

#[tokio::test]
async fn unavailable_node_gets_its_untouched_claims_back() {
    let db = test_db("node_unavailable").await;
    let manifest = jobs_manifest(4, json!({"nodeJob": {"type": "event"}}));
    let node = FakeNode::new(
        Some(manifest),
        Arc::new(|_| Box::pin(async { Err(NodeError::Unavailable) })),
    );
    let jobs = fast_jobs(&db);
    jobs.scheduler().schedule_named("nodeJob", (), ScheduleOptions::new()).await.unwrap();

    let handle = jobs.start_with(Some(node.clone()));
    wait_until(async || !node.calls("jobs.execute").is_empty()).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    handle.stop().await;

    // Paused: one attempt, and the record is as before the claim, retried later.
    assert_eq!(node.calls("jobs.execute").len(), 1);
    let record = find_one(&db, doc! {"jobName": "nodeJob"}).await.unwrap();
    assert_eq!(record.get_i32("tries").unwrap(), 0);
    assert!(record.get("lockId").is_none() && record.get("lockedUntil").is_none());
    assert!(record.get_datetime("nextRunAt").unwrap() > &DateTime::now());
    db.drop().await.unwrap();
}

#[tokio::test]
async fn claims_started_by_node_keep_their_lock_when_node_fails() {
    let db = test_db("node_started").await;
    let collection = records(&db);
    let started_then_failed: Execute = Arc::new(move |body| {
        let records = collection.clone();
        Box::pin(async move {
            let job = &body["job"];
            let filter = doc! {"_id": job["jobId"].as_str().unwrap(), "lockId": job["lockId"].as_str().unwrap()};
            let refresh =
                doc! {"$set": {"lockedUntil": add(DateTime::now(), Duration::from_secs(45))}};
            records.update_one(filter, refresh).await.unwrap();
            Err(NodeError::Unavailable)
        })
    });
    let manifest = jobs_manifest(4, json!({"nodeJob": {"type": "event"}}));
    let node = FakeNode::new(Some(manifest), started_then_failed);
    let jobs = fast_jobs(&db);
    jobs.scheduler().schedule_named("nodeJob", (), ScheduleOptions::new()).await.unwrap();

    let handle = jobs.start_with(Some(node.clone()));
    wait_until(async || !node.calls("jobs.execute").is_empty()).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    handle.stop().await;

    let record = find_one(&db, doc! {"jobName": "nodeJob"}).await.unwrap();
    assert_eq!(record.get_i32("tries").unwrap(), 1);
    assert!(record.get_str("lockId").is_ok());
    db.drop().await.unwrap();
}

#[tokio::test]
async fn rejected_jobs_are_given_back() {
    let db = test_db("node_rejected").await;
    let rejected: Execute =
        Arc::new(|_| Box::pin(async { Ok(json!({"status": "rejected", "reason": "unknownJob"})) }));
    let manifest = jobs_manifest(4, json!({"nodeJob": {"type": "event"}}));
    let node = FakeNode::new(Some(manifest), rejected);
    let jobs = fast_jobs(&db);
    jobs.scheduler().schedule_named("nodeJob", (), ScheduleOptions::new()).await.unwrap();

    let handle = jobs.start_with(Some(node.clone()));
    wait_until(async || !node.calls("jobs.execute").is_empty()).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    handle.stop().await;

    let record = find_one(&db, doc! {"jobName": "nodeJob"}).await.unwrap();
    assert_eq!(record.get_i32("tries").unwrap(), 0);
    assert!(record.get("lockId").is_none());
    db.drop().await.unwrap();
}

#[tokio::test]
async fn asks_node_which_jobs_it_can_take() {
    let db = test_db("node_filter").await;
    let (running, max) = counters();
    let mut manifest = jobs_manifest(
        4,
        json!({"allowed": {"type": "event"}, "denied": {"type": "event", "hasCanTakeJobs": true}}),
    );
    manifest["config"]["hasJobsFilter"] = json!(true);
    let mut node = FakeNode::new(Some(manifest), js_executor(&db, Duration::ZERO, running, max));
    Arc::get_mut(&mut node).unwrap().allowed = Some(vec!["allowed".into()]);
    let jobs = fast_jobs(&db);
    let scheduler = jobs.scheduler();
    scheduler.schedule_named("allowed", (), ScheduleOptions::new()).await.unwrap();
    scheduler.schedule_named("denied", (), ScheduleOptions::new()).await.unwrap();

    let handle = jobs.start_with(Some(node.clone()));
    wait_until(async || find_one(&db, doc! {"jobName": "allowed"}).await.is_none()).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    handle.stop().await;

    let denied = find_one(&db, doc! {"jobName": "denied"}).await.unwrap();
    assert!(denied.get("tries").is_none());
    let filter_calls = node.calls("jobs.filter");
    assert!(filter_calls.iter().all(|call| call["jobNames"].as_array().unwrap().len() == 2));
    db.drop().await.unwrap();
}

#[tokio::test]
async fn claims_node_jobs_once_the_app_registers_them_and_stop_waits_for_them() {
    let db = test_db("node_manifest").await;
    let (running, max) = counters();
    let node =
        FakeNode::new(None, js_executor(&db, Duration::from_millis(300), running.clone(), max));
    let jobs = fast_jobs(&db);
    jobs.scheduler().schedule_named("late", (), ScheduleOptions::new()).await.unwrap();

    let handle = jobs.start_with(Some(node.clone()));
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(node.calls("jobs.execute").is_empty());
    node.manifest
        .send_replace(Some(to_manifest(&jobs_manifest(1, json!({"late": {"type": "event"}})))));
    wait_until(async || running.load(Ordering::SeqCst) == 1).await;
    handle.stop().await;

    assert_eq!(running.load(Ordering::SeqCst), 0);
    assert!(find_one(&db, doc! {"jobName": "late"}).await.is_none());
    db.drop().await.unwrap();
}

#[tokio::test]
async fn each_start_workers_call_keeps_its_own_capacity() {
    let db = test_db("node_groups").await;
    let (migrations_running, migrations_max) = counters();
    let (app_running, app_max) = counters();
    let migrations =
        js_executor(&db, Duration::from_millis(150), migrations_running, migrations_max.clone());
    let app = js_executor(&db, Duration::from_millis(150), app_running, app_max.clone());
    let by_name: Execute = Arc::new(move |body| match body["job"]["name"].as_str() {
        Some("migrations") => migrations(body),
        _ => app(body),
    });
    let mut manifest = jobs_manifest(
        4,
        json!({
            "migrations": {"type": "event", "workersGroup": 0},
            "app": {"type": "event", "workersGroup": 1},
        }),
    );
    manifest["config"]["workersGroups"] = json!([1, 3]);
    let node = FakeNode::new(Some(manifest), by_name);
    let jobs = fast_jobs(&db);
    let scheduler = jobs.scheduler();
    for name in ["migrations", "app"] {
        for _ in 0..4 {
            scheduler.schedule_named(name, (), ScheduleOptions::new()).await.unwrap();
        }
    }

    let handle = jobs.start_with(Some(node));
    wait_until(async || records(&db).count_documents(doc! {}).await.unwrap() == 0).await;
    handle.stop().await;

    assert_eq!(migrations_max.load(Ordering::SeqCst), 1);
    assert_eq!(app_max.load(Ordering::SeqCst), 3);
    db.drop().await.unwrap();
}

#[tokio::test]
async fn interrupted_dispatches_keep_their_lock() {
    let db = test_db("node_interrupted").await;
    let interrupted: Execute = Arc::new(|_| {
        Box::pin(async { Err(NodeError::Interrupted { action: "jobs.execute".into() }) })
    });
    let manifest = jobs_manifest(4, json!({"nodeJob": {"type": "event"}}));
    let node = FakeNode::new(Some(manifest), interrupted);
    let jobs = fast_jobs(&db);
    jobs.scheduler().schedule_named("nodeJob", (), ScheduleOptions::new()).await.unwrap();

    let handle = jobs.start_with(Some(node.clone()));
    wait_until(async || !node.calls("jobs.execute").is_empty()).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    handle.stop().await;

    // Node may have started it: it runs again only when the lock expires.
    let record = find_one(&db, doc! {"jobName": "nodeJob"}).await.unwrap();
    assert_eq!(record.get_i32("tries").unwrap(), 1);
    assert!(record.get_str("lockId").is_ok());
    db.drop().await.unwrap();
}

#[tokio::test]
async fn missing_params_stay_missing_and_null_params_stay_null() {
    let db = test_db("node_missing_params").await;
    let (running, max) = counters();
    let manifest =
        jobs_manifest(4, json!({"rec": {"type": "recurrent"}, "evt": {"type": "event"}}));
    let node = FakeNode::new(Some(manifest), js_executor(&db, Duration::ZERO, running, max));
    let recurrent = doc! {
        "_id": "rec-record", "jobName": "rec", "type": "recurrent", "priority": 100,
        "nextRunAt": DateTime::now(), "partition": 0,
    };
    records(&db).insert_one(recurrent).await.unwrap();
    let jobs = fast_jobs(&db);
    jobs.scheduler().schedule_named("evt", (), ScheduleOptions::new()).await.unwrap();

    let handle = jobs.start_with(Some(node.clone()));
    wait_until(async || node.calls("jobs.execute").len() == 2).await;
    handle.stop().await;

    let sent_params = |name: &str| {
        let call = node.calls("jobs.execute").into_iter().find(|call| call["job"]["name"] == name);
        let bytes = BASE64_STANDARD.decode(call.unwrap()["job"]["paramsBson"].as_str().unwrap());
        orionrs_mongo::bson::from_slice::<Document>(&bytes.unwrap()).unwrap()
    };
    assert_eq!(sent_params("rec"), doc! {});
    assert_eq!(sent_params("evt"), doc! {"params": Bson::Null});
    db.drop().await.unwrap();
}

#[tokio::test]
async fn a_stopped_call_draining_its_jobs_does_not_block_the_others() {
    let db = test_db("node_draining").await;
    let (first_running, first_max) = counters();
    let (second_running, second_max) = counters();
    let first = js_executor(&db, Duration::from_millis(800), first_running.clone(), first_max);
    let second = js_executor(&db, Duration::ZERO, second_running, second_max.clone());
    let by_name: Execute = Arc::new(move |body| match body["job"]["name"].as_str() {
        Some("first") => first(body),
        _ => second(body),
    });
    let mut manifest = jobs_manifest(
        1,
        json!({"first": {"type": "event"}, "second": {"type": "event", "workersGroup": 1}}),
    );
    manifest["config"]["workersGroups"] = json!([1, 1]);
    let node = FakeNode::new(Some(manifest), by_name);
    let jobs = fast_jobs(&db);
    let scheduler = jobs.scheduler();
    scheduler.schedule_named("first", (), ScheduleOptions::new()).await.unwrap();

    let handle = jobs.start_with(Some(node.clone()));
    wait_until(async || first_running.load(Ordering::SeqCst) == 1).await;
    // The first call stops: its job keeps draining and the second call is now group 0.
    let manifest = jobs_manifest(1, json!({"second": {"type": "event"}}));
    node.manifest.send_replace(Some(to_manifest(&manifest)));
    scheduler.schedule_named("second", (), ScheduleOptions::new()).await.unwrap();
    wait_until(async || second_max.load(Ordering::SeqCst) == 1).await;
    let actual_first_still_running = first_running.load(Ordering::SeqCst) == 1;
    handle.stop().await;

    assert!(actual_first_still_running, "the second call ran while the first one was draining");
    db.drop().await.unwrap();
}
