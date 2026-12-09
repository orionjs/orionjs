use std::time::Duration;

use orionrs_mongo::bson::{Bson, DateTime, Document, doc};
use orionrs_mongo::mongodb::IndexModel;
use orionrs_mongo::mongodb::options::IndexOptions;

use super::{AcquisitionHint, EventRecord, JobsRepo, RECORDS_COLLECTION};
use crate::definition::add;
use crate::test_support::{find_one, test_db};

const LOCK: Duration = Duration::from_secs(30);

/// A record the way `JobsRepo.scheduleJob` in dogs inserts it.
fn js_event(name: &str, priority: i32, next_run_at: DateTime, partition: i32) -> Document {
    doc! {
        "_id": uuid::Uuid::now_v7().to_string(),
        "jobName": name,
        "type": "event",
        "priority": priority,
        "nextRunAt": next_run_at,
        "partition": partition,
        "params": {"a": 1},
    }
}

fn with(mut record: Document, key: &str, value: impl Into<Bson>) -> Document {
    record.insert(key, value.into());
    record
}

async fn setup(name: &str, sorted: bool) -> (JobsRepo, orionrs_mongo::mongodb::Database) {
    let db = test_db(&format!("{name}_{sorted}")).await;
    let repo = JobsRepo::new(db.clone()).force_sorted_update_one(sorted);
    repo.ensure_indexes().await;
    (repo, db)
}

fn names(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_string()).collect()
}

async fn claims_by_priority_with_fencing(sorted: bool) {
    let (repo, db) = setup("claim", sorted).await;
    let now = DateTime::now();
    let past = DateTime::from_millis(now.timestamp_millis() - 60_000);
    let records = db.collection::<Document>(RECORDS_COLLECTION);
    let low = js_event("job", 10, past, 0);
    let high = js_event("job", 200, now, 0);
    let skipped = [
        js_event("job", 900, add(now, Duration::from_secs(60)), 0),
        js_event("job", 900, past, 1),
        js_event("other", 900, past, 0),
        with(js_event("job", 900, past, 0), "status", "maxTriesReached"),
        with(js_event("job", 900, past, 0), "lockedUntil", add(now, Duration::from_secs(60))),
    ];
    records.insert_many([low.clone(), high.clone()]).await.unwrap();
    records.insert_many(skipped).await.unwrap();
    let job_names = names(&["job"]);

    let first = repo.claim(&job_names, LOCK, AcquisitionHint::ByJobName, 0).await.unwrap().unwrap();
    let second =
        repo.claim(&job_names, LOCK, AcquisitionHint::GlobalPriority, 0).await.unwrap().unwrap();
    let none = repo.claim(&job_names, LOCK, AcquisitionHint::ByJobName, 0).await.unwrap();

    assert_eq!(first.job.job_id, high.get_str("_id").unwrap());
    assert_eq!(second.job.job_id, low.get_str("_id").unwrap());
    assert!(none.is_none());
    assert_eq!((first.job.tries, first.job.was_stale, first.job.priority), (1, false, 200));
    assert_eq!(first.job.params, Some(Bson::Document(doc! {"a": 1})));
    assert_eq!(first.job.next_run_at, *high.get_datetime("nextRunAt").unwrap(), "when it was due, not now");
    let stored = find_one(&db, doc! {"_id": &first.job.job_id}).await.unwrap();
    assert_eq!(stored.get_str("lockId").unwrap(), first.job.lock_id);
    assert_eq!(stored.get_datetime("lockedUntil").unwrap(), &first.locked_until);
    assert_eq!(stored.get_i32("tries").unwrap(), 1);

    // The lock expires: the next claim is stale, counts a try and fences the old execution.
    records
        .update_one(doc! {"_id": &first.job.job_id}, doc! {"$set": {"lockedUntil": past}})
        .await
        .unwrap();
    let retry = repo.claim(&job_names, LOCK, AcquisitionHint::ByJobName, 0).await.unwrap().unwrap();
    assert_eq!(
        (retry.job.job_id.as_str(), retry.job.tries, retry.job.was_stale),
        (first.job.job_id.as_str(), 2, true)
    );
    assert!(!repo.delete_event_job(&first.job).await.unwrap());
    assert!(!repo.set_priority(&first.job.job_id, &first.job.lock_id, 0).await.unwrap());
    assert!(!repo.update_lock_time(&first.job.job_id, &first.job.lock_id, LOCK).await.unwrap());
    assert!(repo.delete_event_job(&retry.job).await.unwrap());
    db.drop().await.unwrap();
}

#[tokio::test]
async fn claims_with_sorted_update_one() {
    claims_by_priority_with_fencing(true).await;
}

#[tokio::test]
async fn claims_with_find_one_and_update() {
    claims_by_priority_with_fencing(false).await;
}

/// Records written without a partition (dogs before 4.6.5) are claimed in partition 0, in
/// priority order with the partitioned ones, and only there.
async fn claims_records_without_partition_in_partition_zero(sorted: bool) {
    let (repo, db) = setup("legacy_partition", sorted).await;
    let past = DateTime::from_millis(DateTime::now().timestamp_millis() - 60_000);
    let mut legacy = js_event("job", 200, past, 0);
    legacy.remove("partition");
    let partitioned = js_event("job", 100, past, 0);
    let records = db.collection::<Document>(RECORDS_COLLECTION);
    records.insert_many([legacy.clone(), partitioned.clone()]).await.unwrap();
    let job_names = names(&["job"]);

    let other_partition = repo.claim(&job_names, LOCK, AcquisitionHint::ByJobName, 1).await.unwrap();
    assert!(other_partition.is_none());
    let expected = [(AcquisitionHint::ByJobName, &legacy), (AcquisitionHint::GlobalPriority, &partitioned)];
    for (hint, expected) in expected {
        let claimed = repo.claim(&job_names, LOCK, hint, 0).await.unwrap().unwrap();
        assert_eq!(claimed.job.job_id, expected.get_str("_id").unwrap());
    }
    db.drop().await.unwrap();
}

#[tokio::test]
async fn claims_records_without_partition_with_sorted_update_one() {
    claims_records_without_partition_in_partition_zero(true).await;
}

#[tokio::test]
async fn claims_records_without_partition_with_find_one_and_update() {
    claims_records_without_partition_in_partition_zero(false).await;
}

#[tokio::test]
async fn detects_sorted_update_one_on_mongo_8() {
    let db = test_db("detect").await;
    let supported = JobsRepo::new(db.clone()).supports_sorted_update_one().await.unwrap();
    assert!(supported, "localhost:3003 runs MongoDB 8");
    db.drop().await.unwrap();
}

#[tokio::test]
async fn creates_the_same_indexes_as_dogs() {
    let (repo, db) = setup("indexes", true).await;
    let mut records = repo.records.list_index_names().await.unwrap();
    let mut history = repo.history.list_index_names().await.unwrap();
    records.sort();
    history.sort();
    assert_eq!(
        records,
        [
            "_id_",
            "jobName_1",
            "jobs_dogs_records_expires_at_ttl",
            "jobs_dogs_records_lock_id",
            "jobs_dogs_records_partition_job_name_priority_next_run",
            "jobs_dogs_records_partition_priority_next_run",
            "uniqueIdentifier_1",
        ]
    );
    assert_eq!(history, ["_id_", "executionId_1", "expiresAt_1", "jobName_1_startedAt_1"]);
    db.drop().await.unwrap();
}

#[tokio::test]
async fn releases_only_untouched_claims() {
    let (repo, db) = setup("release", true).await;
    let records = db.collection::<Document>(RECORDS_COLLECTION);
    records.insert_one(js_event("job", 100, DateTime::now(), 0)).await.unwrap();
    let job_names = names(&["job"]);
    let claimed =
        repo.claim(&job_names, LOCK, AcquisitionHint::ByJobName, 0).await.unwrap().unwrap();
    let later = add(DateTime::now(), Duration::from_secs(5));

    let touched = repo.release_claim(&claimed.job, later, Some(later)).await.unwrap();
    let released =
        repo.release_claim(&claimed.job, later, Some(claimed.locked_until)).await.unwrap();

    assert!(!touched);
    assert!(released);
    let stored = find_one(&db, doc! {"_id": &claimed.job.job_id}).await.unwrap();
    assert_eq!(stored.get_i32("tries").unwrap(), 0);
    assert!(stored.get("lockId").is_none() && stored.get("lockedUntil").is_none());
    assert_eq!(stored.get_datetime("nextRunAt").unwrap(), &later);
    db.drop().await.unwrap();
}

#[tokio::test]
async fn marks_max_tries_reached_with_retention() {
    let (repo, db) = setup("max_tries", true).await;
    let records = db.collection::<Document>(RECORDS_COLLECTION);
    records.insert_one(js_event("job", 100, DateTime::now(), 0)).await.unwrap();
    let claimed =
        repo.claim(&names(&["job"]), LOCK, AcquisitionHint::ByJobName, 0).await.unwrap().unwrap();

    assert!(
        repo.mark_max_tries_reached(&claimed.job, Some(Duration::from_secs(60))).await.unwrap()
    );
    let stored = find_one(&db, doc! {"_id": &claimed.job.job_id}).await.unwrap();
    let reached_at = stored.get_datetime("maxTriesReachedAt").unwrap().timestamp_millis();
    assert_eq!(stored.get_str("status").unwrap(), "maxTriesReached");
    assert_eq!(stored.get_datetime("expiresAt").unwrap().timestamp_millis(), reached_at + 60_000);
    assert!(stored.get("lockId").is_none());

    let other = names(&["other"]);
    repo.ensure_max_tries_reached_retention(&other, None).await.unwrap();
    let stored = find_one(&db, doc! {"_id": &claimed.job.job_id}).await.unwrap();
    assert!(stored.get_datetime("expiresAt").is_ok(), "other jobs keep their retention");
    let job = names(&["job"]);
    repo.ensure_max_tries_reached_retention(&job, Some(Duration::from_secs(120))).await.unwrap();
    let stored = find_one(&db, doc! {"_id": &claimed.job.job_id}).await.unwrap();
    assert_eq!(stored.get_datetime("expiresAt").unwrap().timestamp_millis(), reached_at + 120_000);
    repo.ensure_max_tries_reached_retention(&job, None).await.unwrap();
    let stored = find_one(&db, doc! {"_id": &claimed.job.job_id}).await.unwrap();
    assert!(stored.get("expiresAt").is_none());
    db.drop().await.unwrap();
}

#[tokio::test]
async fn reconciles_invalid_partitions_of_unlocked_records() {
    let (repo, db) = setup("reconcile", true).await;
    let records = db.collection::<Document>(RECORDS_COLLECTION);
    let mut legacy = js_event("job", 100, DateTime::now(), 0);
    legacy.remove("partition");
    let out_of_range = js_event("job", 100, DateTime::now(), 7);
    let locked =
        with(js_event("job", 100, DateTime::now(), 9), "lockedUntil", add(DateTime::now(), LOCK));
    records.insert_many([legacy.clone(), out_of_range.clone(), locked.clone()]).await.unwrap();

    let modified = repo.reconcile_partitions(&names(&["job"]), 2, 500).await.unwrap();

    assert_eq!(modified, 2);
    for record in [legacy, out_of_range] {
        let stored = find_one(&db, doc! {"_id": record.get_str("_id").unwrap()}).await.unwrap();
        assert!((0..2).contains(&stored.get_i32("partition").unwrap()));
    }
    let stored = find_one(&db, doc! {"_id": locked.get_str("_id").unwrap()}).await.unwrap();
    assert_eq!(stored.get_i32("partition").unwrap(), 9);
    let time = repo
        .acquisition_execution_time(&names(&["job"]), AcquisitionHint::GlobalPriority, 0)
        .await
        .unwrap();
    assert!(time >= 0.0);
    db.drop().await.unwrap();
}

#[tokio::test]
async fn probes_a_database_without_the_partition_indexes() {
    let db = test_db("probe_without_indexes").await;
    let repo = JobsRepo::new(db.clone());
    db.collection::<Document>(RECORDS_COLLECTION).insert_one(js_event("job", 100, DateTime::now(), 0)).await.unwrap();

    for hint in [AcquisitionHint::ByJobName, AcquisitionHint::GlobalPriority] {
        let time = repo.acquisition_execution_time(&names(&["job"]), hint, 0).await.unwrap();
        assert!(time >= 0.0);
    }
    db.drop().await.unwrap();
}

fn keyed_event(unique_identifier: &str) -> EventRecord {
    EventRecord {
        name: "job".into(),
        params: Bson::Null,
        next_run_at: DateTime::now(),
        priority: 100,
        unique_identifier: Some(unique_identifier.into()),
        partition: 0,
    }
}

/// A failure creating the unique index isn't remembered: the next keyed write creates it.
#[tokio::test]
async fn keyed_writes_retry_the_unique_index_until_it_exists() {
    let db = test_db("unique_index_retry").await;
    let repo = JobsRepo::new(db.clone());
    // MongoDB can't index a view, so creating every index fails.
    db.create_collection(RECORDS_COLLECTION).view_on("missing".to_string()).pipeline(vec![]).await.unwrap();
    assert!(repo.insert_event(keyed_event("a")).await.is_err());
    let counts = repo.insert_events(vec![keyed_event("b")]).await;
    assert_eq!(counts.errors.len(), 1);

    db.collection::<Document>(RECORDS_COLLECTION).drop().await.unwrap();
    assert!(repo.insert_event(keyed_event("a")).await.unwrap());
    let index_names = db.collection::<Document>(RECORDS_COLLECTION).list_index_names().await.unwrap();
    assert!(index_names.iter().any(|name| name == "uniqueIdentifier_1"));
    assert!(!repo.insert_event(keyed_event("a")).await.unwrap());
    db.drop().await.unwrap();
}

/// An index on uniqueIdentifier with other options (like one an older version created) is kept.
#[tokio::test]
async fn keyed_writes_tolerate_a_conflicting_unique_index() {
    let db = test_db("unique_index_conflict").await;
    let model = IndexModel::builder()
        .keys(doc! {"uniqueIdentifier": 1})
        .options(IndexOptions::builder().name("uniqueIdentifier_1".to_string()).build())
        .build();
    db.collection::<Document>(RECORDS_COLLECTION).create_index(model).await.unwrap();
    let repo = JobsRepo::new(db.clone());

    assert!(repo.insert_event(keyed_event("a")).await.unwrap());
    assert!(repo.unique_identifier_index.initialized());
    db.drop().await.unwrap();
}

#[tokio::test]
async fn advances_only_pending_events_to_an_earlier_date() {
    let (repo, db) = setup("advance_pending", true).await;
    let records = db.collection::<Document>(RECORDS_COLLECTION);
    let now = DateTime::now();
    let later = add(now, Duration::from_secs(3600));
    let keyed = |id: &str| with(js_event("job", 100, later, 0), "uniqueIdentifier", id);
    let expired = DateTime::from_millis(now.timestamp_millis() - 1000);
    records
        .insert_many([
            keyed("pending"),
            with(keyed("locked"), "lockedUntil", add(now, LOCK)),
            with(keyed("expired"), "lockedUntil", expired),
            with(keyed("exhausted"), "status", "maxTriesReached"),
            with(js_event("other", 100, later, 0), "uniqueIdentifier", "other"),
        ])
        .await
        .unwrap();

    assert!(repo.advance_pending("job", "pending", now).await.unwrap());
    assert!(!repo.advance_pending("job", "pending", later).await.unwrap(), "only moves earlier");
    assert!(!repo.advance_pending("job", "locked", now).await.unwrap());
    assert!(repo.advance_pending("job", "expired", now).await.unwrap());
    assert!(!repo.advance_pending("job", "exhausted", now).await.unwrap());
    assert!(!repo.advance_pending("job", "other", now).await.unwrap(), "scoped to the job name");
    assert!(!repo.advance_pending("job", "missing", now).await.unwrap());
    let expected = [("pending", now), ("locked", later), ("exhausted", later), ("other", later)];
    for (id, next_run_at) in expected {
        let stored = find_one(&db, doc! {"uniqueIdentifier": id}).await.unwrap();
        assert_eq!(*stored.get_datetime("nextRunAt").unwrap(), next_run_at, "{id}");
    }
    db.drop().await.unwrap();
}

#[tokio::test]
async fn removes_only_exhausted_events() {
    let (repo, db) = setup("remove_exhausted", true).await;
    let records = db.collection::<Document>(RECORDS_COLLECTION);
    let keyed = |name: &str, id: &str| {
        with(js_event(name, 100, DateTime::now(), 0), "uniqueIdentifier", id)
    };
    records
        .insert_many([
            keyed("job", "pending"),
            with(keyed("job", "exhausted"), "status", "maxTriesReached"),
            with(keyed("other", "other"), "status", "maxTriesReached"),
        ])
        .await
        .unwrap();

    assert!(!repo.remove_exhausted("job", "pending").await.unwrap());
    assert!(!repo.remove_exhausted("job", "other").await.unwrap(), "scoped to the job name");
    assert!(repo.remove_exhausted("job", "exhausted").await.unwrap());
    assert!(!repo.remove_exhausted("job", "exhausted").await.unwrap());
    assert!(find_one(&db, doc! {"uniqueIdentifier": "exhausted"}).await.is_none());
    assert!(find_one(&db, doc! {"uniqueIdentifier": "pending"}).await.is_some());
    assert!(find_one(&db, doc! {"uniqueIdentifier": "other"}).await.is_some());
    db.drop().await.unwrap();
}

#[tokio::test]
async fn cancels_only_pending_events() {
    let (repo, db) = setup("cancel_pending", true).await;
    let records = db.collection::<Document>(RECORDS_COLLECTION);
    let now = DateTime::now();
    let keyed = |name: &str, id: &str| with(js_event(name, 100, now, 0), "uniqueIdentifier", id);
    let expired = DateTime::from_millis(now.timestamp_millis() - 1000);
    records
        .insert_many([
            keyed("job", "pending"),
            with(keyed("job", "locked"), "lockedUntil", add(now, LOCK)),
            with(keyed("job", "expired"), "lockedUntil", expired),
            with(keyed("job", "exhausted"), "status", "maxTriesReached"),
            keyed("other", "other"),
        ])
        .await
        .unwrap();

    assert!(repo.cancel_pending("job", "pending").await.unwrap());
    assert!(!repo.cancel_pending("job", "pending").await.unwrap(), "already deleted");
    assert!(!repo.cancel_pending("job", "locked").await.unwrap(), "running");
    assert!(repo.cancel_pending("job", "expired").await.unwrap());
    assert!(!repo.cancel_pending("job", "exhausted").await.unwrap());
    assert!(!repo.cancel_pending("job", "other").await.unwrap(), "scoped to the job name");
    assert!(!repo.cancel_pending("job", "missing").await.unwrap());
    for (id, kept) in [("pending", false), ("locked", true), ("expired", false), ("exhausted", true), ("other", true)] {
        assert_eq!(find_one(&db, doc! {"uniqueIdentifier": id}).await.is_some(), kept, "{id}");
    }
    db.drop().await.unwrap();
}
