//! Compatibility with `@orion-js/dogs`, using the built packages of this repo with bun:
//! events scheduled from JS run in Rust, events scheduled from Rust run in a v4 worker, and
//! a real Orionjs app in host mode runs its jobs dispatched by Rust.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::sync::{Arc, Mutex};

use common::*;
use orionrs_core::node::{Node, NodeProcess};
use orionrs_jobs::{EventJob, Job, Jobs, ScheduleOptions};
use orionrs_mongo::bson::{DateTime, Document, doc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

fn fixture(name: &str) -> String {
    format!("{}/tests/node/{name}", env!("CARGO_MANIFEST_DIR"))
}

fn mongo_url(db: &orionrs_mongo::mongodb::Database) -> String {
    format!("mongodb://localhost:3003/{}?directConnection=true", db.name())
}

async fn has_bun() -> bool {
    let found = tokio::process::Command::new("bun").arg("--version").output().await.is_ok();
    if !found {
        eprintln!("Skipping: bun is not installed");
    }
    found
}

/// Runs a fixture and returns the JSON it printed after `RESULT `.
async fn run_bun(script: &str, envs: &[(&str, &str)], args: &[&str]) -> Value {
    let output = tokio::process::Command::new("bun")
        .arg("run")
        .arg(fixture(script))
        .args(args)
        .envs(envs.iter().copied())
        .output()
        .await
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "{script} failed: {stdout}{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let line = stdout.lines().find_map(|line| line.strip_prefix("RESULT ")).expect("a RESULT line");
    serde_json::from_str(line).unwrap()
}

#[derive(Deserialize, Debug, Clone, PartialEq)]
struct FromJs {
    at: DateTime,
    count: i32,
    ratio: f64,
    tags: Vec<String>,
}

impl Job for FromJs {
    const NAME: &'static str = "fromJs";
}

/// Defined in `run_in_v4.ts`.
#[derive(Serialize)]
struct FromRust {
    at: DateTime,
    count: i32,
}

impl Job for FromRust {
    const NAME: &'static str = "fromRust";
}

/// Defined in `host_app.ts`.
#[derive(Serialize)]
struct NodeEcho {
    at: DateTime,
    count: i32,
}

impl Job for NodeEcho {
    const NAME: &'static str = "nodeEcho";
}

/// Defined in `host_app.ts`.
#[derive(Serialize)]
struct NodeFail {}

impl Job for NodeFail {
    const NAME: &'static str = "nodeFail";
}

#[derive(Serialize, Deserialize)]
struct RustJob {}

impl Job for RustJob {
    const NAME: &'static str = "rustJob";
}

#[tokio::test]
async fn events_scheduled_from_js_run_in_rust() {
    if !has_bun().await {
        return;
    }
    let db = test_db("from_js").await;
    let url = mongo_url(&db);
    let scheduled =
        run_bun("schedule_from_js.ts", &[("MONGO_URL", &url), ("ORION_HOST", "rust")], &[]).await;
    assert_eq!(scheduled["scheduledCount"], 2);

    let received = Arc::new(Mutex::new(Vec::new()));
    let job_received = received.clone();
    let from_js = EventJob::new(move |params: FromJs, context| {
        let received = job_received.clone();
        async move {
            received.lock().unwrap().push((params, context.record().priority));
            Ok(())
        }
    });
    let config = orionrs_jobs::JobsConfig { n_partitions: 2, ..fast_config() };
    let handle = Jobs::new(db.clone()).with_config(config).job(from_js).start(None);
    wait_until(async || received.lock().unwrap().len() == 3).await;
    wait_until(async || records(&db).count_documents(doc! {}).await.unwrap() == 0).await;
    handle.stop().await;

    let mut received = received.lock().unwrap().clone();
    received.sort_by_key(|(params, _)| params.count);
    let at = DateTime::from_millis(1_735_689_600_000);
    let expected = vec![
        (FromJs { at, count: 1, ratio: 1.5, tags: vec!["a".into()] }, 100),
        (FromJs { at, count: 2, ratio: 2.5, tags: vec![] }, 100),
        (FromJs { at, count: 3, ratio: 3.5, tags: vec!["b".into(), "c".into()] }, 10),
    ];
    assert_eq!(received, expected);
    db.drop().await.unwrap();
}

#[tokio::test]
async fn events_scheduled_from_rust_run_in_a_v4_worker() {
    if !has_bun().await {
        return;
    }
    let db = test_db("to_v4").await;
    let scheduler = Jobs::new(db.clone()).scheduler();
    let at = DateTime::from_millis(1_735_689_600_000);
    for count in [1, 2] {
        scheduler.schedule(&FromRust { at, count }, ScheduleOptions::new()).await.unwrap();
    }

    let seen = run_bun("run_in_v4.ts", &[("MONGO_URL", &mongo_url(&db))], &["2"]).await;

    let mut seen = seen.as_array().unwrap().clone();
    seen.sort_by_key(|item| item["count"].as_i64());
    assert_eq!(
        seen,
        [
            serde_json::json!({"isDate": true, "count": 1}),
            serde_json::json!({"isDate": true, "count": 2})
        ]
    );
    assert_eq!(records(&db).count_documents(doc! {}).await.unwrap(), 0);
    let executions =
        find_all(&history(&db), doc! {"jobName": "fromRust", "status": "success"}).await;
    assert_eq!(executions.len(), 2);
    db.drop().await.unwrap();
}

#[tokio::test]
async fn a_real_orionjs_app_runs_the_jobs_rust_dispatches() {
    if !has_bun().await {
        return;
    }
    let db = test_db("host_app").await;
    let command =
        format!("MONGO_URL='{}' exec bun run '{}'", mongo_url(&db), fixture("host_app.ts"));
    let (process, _exited) = NodeProcess::start(&Node::command(command), &["jobs"]).unwrap();
    let rust_runs = Arc::new(Mutex::new(0));
    let job_runs = rust_runs.clone();
    let rust_job = EventJob::new(move |_: RustJob, _| {
        let runs = job_runs.clone();
        async move {
            *runs.lock().unwrap() += 1;
            Ok(())
        }
    });
    let jobs = Jobs::new(db.clone()).with_config(fast_config()).job(rust_job);
    let scheduler = jobs.scheduler();
    let handle = jobs.start(Some(process.client()));

    let at = DateTime::from_millis(1_735_689_600_123);
    scheduler.schedule(&NodeEcho { at, count: 3 }, ScheduleOptions::new()).await.unwrap();
    scheduler.schedule(&NodeFail {}, ScheduleOptions::new()).await.unwrap();
    scheduler.schedule(&RustJob {}, ScheduleOptions::new()).await.unwrap();
    let success = |name: &'static str| {
        let history = history(&db);
        async move { find_one(&history, doc! {"jobName": name, "status": "success"}).await }
    };
    wait_until(async || success("nodeEcho").await.is_some()).await;
    wait_until(async || success("nodeMaxTries").await.is_some()).await;
    wait_until(async || *rust_runs.lock().unwrap() == 1).await;
    wait_until(async || success("orionjsRunMigrations").await.is_some()).await;
    handle.stop().await;
    process.stop().await;

    let echo: Document = success("nodeEcho").await.unwrap();
    let result = echo.get_document("result").unwrap();
    assert_eq!(
        result,
        &doc! {"isDate": true, "at": "2025-01-01T00:00:00.123Z", "count": 3, "tries": 1}
    );
    let failed = find_one(&records(&db), doc! {"jobName": "nodeFail"}).await.unwrap();
    assert_eq!(failed.get_str("status").unwrap(), "maxTriesReached");
    let errors = find_all(&history(&db), doc! {"jobName": "nodeFail", "status": "error"}).await;
    assert_eq!(errors.len(), 2);
    assert_eq!(errors[0].get_str("errorMessage").unwrap(), "js boom");
    let max_tries = success("nodeMaxTries").await.unwrap();
    assert_eq!(max_tries.get_document("result").unwrap(), &doc! {"maxTriesReached": 1});
    let migrations = db.collection::<Document>("orionjs.migrations");
    let migration = find_one(&migrations, doc! {"name": "rustHostMigration"}).await;
    assert!(migration.is_some(), "the migration ran through the Rust host");
    db.drop().await.unwrap();
}
