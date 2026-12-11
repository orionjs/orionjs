#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Duration;

use common::*;
use orionrs_core::{Error, ResultExt};
use orionrs_jobs::{EventJob, Job, Jobs, JobsConfig, OnError, RecurrentJob, ScheduleOptions};
use orionrs_mongo::bson::{Bson, DateTime, Document, doc};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
struct Greeting {
    name: String,
    at: DateTime,
}

impl Job for Greeting {
    const NAME: &'static str = "greet";
}

/// A job defined in JS: `None` schedules it without params.
#[derive(Serialize)]
#[serde(transparent)]
struct JsJob(Option<Document>);

impl Job for JsJob {
    const NAME: &'static str = "jsJob";
}

/// Declares jobs whose params are empty.
macro_rules! empty_jobs {
    ($($params:ident = $name:literal),* $(,)?) => {$(
        #[derive(Serialize, Deserialize)]
        struct $params {}

        impl Job for $params {
            const NAME: &'static str = $name;
        }
    )*};
}

empty_jobs!(
    Many = "many",
    Fail = "fail",
    Flaky = "flaky",
    Steal = "steal",
    Extended = "extended",
    Stale = "stale",
    Slow = "slow",
    Renewed = "renewed",
    Stolen = "stolen",
    Adjusted = "adjusted",
);

fn counter() -> Arc<AtomicU32> {
    Arc::new(AtomicU32::new(0))
}

#[tokio::test]
async fn recurrent_jobs_run_and_reschedule() {
    let db = test_db("recurrent").await;
    let runs = counter();
    let job_runs = runs.clone();
    let job = RecurrentJob::every("tick", Duration::from_millis(100), move |context| {
        let runs = job_runs.clone();
        async move {
            assert_eq!(context.tries(), 1);
            Ok(i32::try_from(runs.fetch_add(1, Ordering::SeqCst)).unwrap())
        }
    })
    .priority(7);

    let handle = Jobs::new(db.clone()).with_config(fast_config()).job(job).start();
    wait_until(async || runs.load(Ordering::SeqCst) >= 2).await;
    handle.stop().await;

    let record = find_one(&records(&db), by_name("tick")).await.unwrap();
    assert_eq!(record.get_str("type").unwrap(), "recurrent");
    assert_eq!(record.get_i32("priority").unwrap(), 7);
    assert_eq!(record.get_i32("tries").unwrap(), 0);
    assert_eq!(record.get_i32("partition").unwrap(), 0);
    assert!(record.get("lockId").is_none() && record.get("lockedUntil").is_none());
    assert!(record.get_datetime("nextRunAt").unwrap() > record.get_datetime("lastRunAt").unwrap());
    let executions = find_all(&history(&db), by_name("tick")).await;
    assert!(executions.len() >= 2);
    assert!(executions.iter().all(|execution| execution.get_str("status").unwrap() == "success"));
    assert!(executions.iter().any(|execution| execution.get("result") == Some(&Bson::Int32(1))));
    db.drop().await.unwrap();
}

#[tokio::test]
async fn cron_jobs_schedule_their_next_run() {
    let db = test_db("cron").await;
    let job = RecurrentJob::cron("hourly", "0 * * * *", "America/Santiago", |_| async { Ok(()) })
        .unwrap();
    assert!(RecurrentJob::cron("bad", "not a cron", "UTC", |_| async { Ok(()) }).is_err());
    assert!(RecurrentJob::cron("bad", "0 * * * *", "Mars/Olympus", |_| async { Ok(()) }).is_err());

    let handle = Jobs::new(db.clone()).with_config(fast_config()).job(job).start();
    wait_until(async || find_all(&history(&db), by_name("hourly")).await.len() == 1).await;
    handle.stop().await;

    let record = find_one(&records(&db), by_name("hourly")).await.unwrap();
    let next_run = record.get_datetime("nextRunAt").unwrap().timestamp_millis();
    assert_eq!(next_run % 3_600_000, 0, "Santiago is a whole-hour offset");
    assert!(next_run > DateTime::now().timestamp_millis());
    db.drop().await.unwrap();
}

#[tokio::test]
async fn event_jobs_run_with_typed_params_and_are_deleted() {
    let db = test_db("event").await;
    let received = Arc::new(std::sync::Mutex::new(Vec::new()));
    let job_received = received.clone();
    let greet = EventJob::new(move |params: Greeting, context| {
        let received = job_received.clone();
        async move {
            assert!(!context.record().was_stale);
            received.lock().unwrap().push(params.clone());
            Ok(doc! {"greeted": params.name})
        }
    });
    let jobs = Jobs::new(db.clone()).with_config(fast_config()).job(greet);
    let scheduler = jobs.scheduler();
    let input = Greeting { name: "Ada".into(), at: DateTime::from_millis(1_735_689_600_000) };

    let handle = jobs.start();
    scheduler.schedule(&input, ScheduleOptions::new()).await.unwrap();
    wait_until(async || received.lock().unwrap().len() == 1).await;
    wait_until(async || find_all(&history(&db), by_name("greet")).await.len() == 1).await;
    handle.stop().await;

    assert_eq!(received.lock().unwrap()[0], input);
    assert!(find_one(&records(&db), by_name("greet")).await.is_none());
    let execution = find_one(&history(&db), by_name("greet")).await.unwrap();
    assert_eq!(execution.get_str("status").unwrap(), "success");
    assert_eq!(execution.get_document("result").unwrap(), &doc! {"greeted": "Ada"});
    assert_eq!(execution.get_document("params").unwrap().get_datetime("at").unwrap(), &input.at);
    assert_eq!(execution.get("errorMessage"), Some(&Bson::Null));
    db.drop().await.unwrap();
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
struct Reminder {
    #[serde(with = "orionrs_mongo::date")]
    remind_at: DateTime,
    #[serde(default, with = "orionrs_mongo::date::option")]
    until: Option<DateTime>,
}

impl Job for Reminder {
    const NAME: &'static str = "remind";
}

/// The params orionrs 5.2 stored: the date as an ISO string.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ReminderOf52 {
    remind_at: String,
}

impl Job for ReminderOf52 {
    const NAME: &'static str = "remind";
}

/// `orionrs_mongo::date` params and results are BSON dates, like a JS `Date` in dogs, and
/// params stored as ISO strings still decode.
#[tokio::test]
async fn stores_mongo_dates_as_dates_and_reads_old_strings() {
    let db = test_db("mongo_dates").await;
    let at = DateTime::from_millis(1_735_689_600_123);
    let received = Arc::new(std::sync::Mutex::new(Vec::new()));
    let job_received = received.clone();
    let remind = EventJob::new(move |params: Reminder, _| {
        job_received.lock().unwrap().push(params.clone());
        async move { Ok(params) }
    });
    let jobs = Jobs::new(db.clone()).with_config(fast_config()).job(remind);
    let scheduler = jobs.scheduler();
    let reminder = Reminder { remind_at: at, until: Some(at) };
    let later = ScheduleOptions::new().run_in(Duration::from_secs(3600));
    scheduler.schedule(&reminder, later.clone().unique_identifier("one")).await.unwrap();
    let many = scheduler.schedule_many([(reminder.clone(), later.unique_identifier("many"))]).await;
    assert_eq!(many.scheduled_count, 1);
    for record in find_all(&records(&db), by_name("remind")).await {
        assert_eq!(record.get_document("params").unwrap(), &doc! {"remindAt": at, "until": at});
    }
    records(&db).delete_many(doc! {}).await.unwrap();

    let handle = jobs.start();
    scheduler.schedule(&ReminderOf52 { remind_at: "2025-01-01T00:00:00.123Z".into() }, ScheduleOptions::new()).await.unwrap();
    wait_until(async || find_all(&history(&db), by_name("remind")).await.len() == 1).await;
    handle.stop().await;

    assert_eq!(received.lock().unwrap().as_slice(), &[Reminder { remind_at: at, until: None }]);
    let execution = find_one(&history(&db), by_name("remind")).await.unwrap();
    assert_eq!(execution.get_document("result").unwrap(), &doc! {"remindAt": at, "until": null});
    db.drop().await.unwrap();
}

#[tokio::test]
async fn scheduled_records_match_the_ones_dogs_writes() {
    let db = test_db("schedule").await;
    let jobs = Jobs::new(db.clone()).with_config(JobsConfig { n_partitions: 4, ..fast_config() });
    let scheduler = jobs.scheduler();
    let options =
        ScheduleOptions::new().run_in(Duration::from_secs(60)).priority(5).unique_identifier("u1");

    let first = scheduler.schedule(&JsJob(Some(doc! {"a": 1})), options.clone()).await.unwrap();
    let duplicate = scheduler.schedule(&JsJob(Some(doc! {"a": 2})), options).await.unwrap();
    scheduler.schedule(&JsJob(None), ScheduleOptions::new()).await.unwrap();
    let many = scheduler
        .schedule_many([
            (Many {}, ScheduleOptions::new()),
            (Many {}, ScheduleOptions::new().unique_identifier("u1")),
            (Many {}, ScheduleOptions::new().unique_identifier("u2")),
        ])
        .await;

    assert!(first && !duplicate);
    assert_eq!((many.scheduled_count, many.skipped_count, many.errors.len()), (2, 1, 0));
    let unique = find_one(&records(&db), doc! {"uniqueIdentifier": "u1"}).await.unwrap();
    let id = unique.get_str("_id").unwrap();
    assert_eq!(uuid::Uuid::parse_str(id).unwrap().get_version_num(), 7);
    assert_eq!(unique.get_str("type").unwrap(), "event");
    assert_eq!(unique.get_i32("priority").unwrap(), 5);
    assert!((0..4).contains(&unique.get_i32("partition").unwrap()));
    assert_eq!(unique.get_document("params").unwrap(), &doc! {"a": 1});
    assert!(unique.get_datetime("nextRunAt").unwrap() > &DateTime::now());
    let without_params =
        find_one(&records(&db), doc! {"jobName": "jsJob", "uniqueIdentifier": {"$exists": false}})
            .await;
    let without_params = without_params.unwrap();
    assert_eq!(without_params.get("params"), Some(&Bson::Null));
    assert_eq!(without_params.get_i32("priority").unwrap(), 100);
    db.drop().await.unwrap();
}

#[tokio::test]
async fn failing_events_retry_until_max_tries() {
    let db = test_db("max_tries").await;
    let runs = counter();
    let job_runs = runs.clone();
    let fail = EventJob::new(move |_: Fail, context| {
        let runs = job_runs.clone();
        async move {
            runs.fetch_add(1, Ordering::SeqCst);
            assert_eq!(context.tries(), runs.load(Ordering::SeqCst));
            Err::<(), _>(Error::internal("boom"))
        }
    })
    .max_tries(3)
    .on_error(|error, _| {
        assert_eq!(error.to_string(), "boom");
        OnError::Retry(Duration::ZERO)
    });
    let reached = Arc::new(std::sync::Mutex::new(Vec::new()));
    let reached_jobs = reached.clone();
    let jobs = Jobs::new(db.clone())
        .with_config(fast_config())
        .job(fail)
        .on_max_tries_reached(move |job| {
            reached_jobs.lock().unwrap().push((job.name, job.tries));
            async { Err(Error::internal("the alert failed")) }
        });
    let scheduler = jobs.scheduler();

    let handle = jobs.start();
    scheduler.schedule(&Fail {}, ScheduleOptions::new()).await.unwrap();
    wait_until(async || {
        let record = find_one(&records(&db), by_name("fail")).await.unwrap();
        record.get_str("status").is_ok()
    })
    .await;
    handle.stop().await;

    assert_eq!(runs.load(Ordering::SeqCst), 3);
    assert_eq!(*reached.lock().unwrap(), vec![("fail".to_string(), 4)]);
    let record = find_one(&records(&db), by_name("fail")).await.unwrap();
    assert_eq!(record.get_str("status").unwrap(), "maxTriesReached");
    assert_eq!(record.get_i32("tries").unwrap(), 4);
    assert!(record.get_datetime("expiresAt").is_ok() && record.get("lockId").is_none());
    let errors = find_all(&history(&db), doc! {"jobName": "fail", "status": "error"}).await;
    assert_eq!(errors.len(), 3);
    assert!(errors.iter().all(|error| error.get_str("errorMessage").unwrap() == "boom"));
    db.drop().await.unwrap();
}

#[tokio::test]
async fn events_without_on_error_run_again_when_the_lock_expires() {
    let db = test_db("no_on_error").await;
    let tries = Arc::new(std::sync::Mutex::new(Vec::new()));
    let job_tries = tries.clone();
    let flaky = EventJob::new(move |_: Flaky, context| {
        let tries = job_tries.clone();
        async move {
            tries.lock().unwrap().push((context.tries(), context.record().was_stale));
            if context.tries() == 1 {
                return Err(Error::internal("first try fails"));
            }
            Ok(())
        }
    })
    .lock_time(Duration::from_millis(200));
    let jobs = Jobs::new(db.clone()).with_config(fast_config()).job(flaky);
    let scheduler = jobs.scheduler();

    let handle = jobs.start();
    scheduler.schedule(&Flaky {}, ScheduleOptions::new()).await.unwrap();
    wait_until(async || find_one(&records(&db), by_name("flaky")).await.is_none()).await;
    handle.stop().await;

    assert_eq!(*tries.lock().unwrap(), [(1, false), (2, true)]);
    db.drop().await.unwrap();
}

#[tokio::test]
async fn a_newer_claim_fences_a_finished_execution() {
    let db = test_db("fencing").await;
    let records_collection = records(&db);
    let steal = EventJob::new(move |_: Steal, context| {
        let records = records_collection.clone();
        async move {
            // Another worker takes the job while this execution runs.
            let filter = doc! {"_id": &context.record().job_id};
            records.update_one(filter, doc! {"$set": {"lockId": "other"}}).await.internal()?;
            Ok(())
        }
    });
    let jobs = Jobs::new(db.clone()).with_config(fast_config()).job(steal);
    let scheduler = jobs.scheduler();

    let handle = jobs.start();
    scheduler.schedule(&Steal {}, ScheduleOptions::new()).await.unwrap();
    wait_until(async || find_one(&history(&db), by_name("steal")).await.is_some()).await;
    handle.stop().await;

    let record = find_one(&records(&db), by_name("steal")).await.unwrap();
    assert_eq!(record.get_str("lockId").unwrap(), "other");
    let execution = find_one(&history(&db), by_name("steal")).await.unwrap();
    assert_eq!(execution.get_str("status").unwrap(), "stale");
    db.drop().await.unwrap();
}

#[tokio::test]
async fn long_jobs_extend_their_lock_or_become_stale() {
    let db = test_db("stale").await;
    let lock_time = Duration::from_millis(150);
    let extended = EventJob::new(|_: Extended, context| async move {
        for _ in 0..8 {
            tokio::time::sleep(Duration::from_millis(50)).await;
            context.extend_lock_time(Duration::from_millis(150)).await?;
        }
        assert!(!context.is_stale());
        Ok(())
    })
    .lock_time(lock_time);
    let stale_runs = Arc::new(std::sync::Mutex::new(Vec::new()));
    let job_stale_runs = stale_runs.clone();
    let stale = EventJob::new(move |_: Stale, context| {
        let runs = job_stale_runs.clone();
        async move {
            let record = context.record();
            runs.lock().unwrap().push((record.tries, record.was_stale, record.priority));
            if context.tries() == 1 {
                // `onStale` of dogs.
                tokio::time::timeout(Duration::from_secs(5), context.stale()).await.unwrap();
                assert!(context.is_stale());
            }
            Ok(())
        }
    })
    .lock_time(lock_time);
    let jobs = Jobs::new(db.clone()).with_config(fast_config()).job(extended).job(stale);
    let scheduler = jobs.scheduler();

    let handle = jobs.start();
    scheduler.schedule(&Extended {}, ScheduleOptions::new()).await.unwrap();
    scheduler.schedule(&Stale {}, ScheduleOptions::new()).await.unwrap();
    wait_until(async || {
        find_one(&history(&db), doc! {"jobName": "stale", "status": "stale"}).await.is_some()
    })
    .await;
    wait_until(async || {
        find_one(&records(&db), by_name("stale")).await.is_none()
            && find_one(&records(&db), by_name("extended")).await.is_none()
    })
    .await;
    handle.stop().await;

    // The stale retry runs with its priority lowered to 0.
    assert_eq!(*stale_runs.lock().unwrap(), [(1, false, 100), (2, true, 0)]);
    let extended_runs = find_all(&history(&db), by_name("extended")).await;
    assert_eq!(extended_runs.len(), 1);
    assert_eq!(extended_runs[0].get_str("status").unwrap(), "success");
    db.drop().await.unwrap();
}

/// A job that runs for several lock times keeps its lock with `renew_lock`: another host with
/// the same job never claims it.
#[tokio::test]
async fn renewing_jobs_keep_their_lock_past_lock_time() {
    let db = test_db("renew_lock").await;
    let runs = counter();
    let renewed = || {
        let runs = runs.clone();
        EventJob::new(move |_: Renewed, context| {
            let runs = runs.clone();
            async move {
                runs.fetch_add(1, Ordering::SeqCst);
                tokio::time::sleep(Duration::from_millis(1000)).await;
                assert!(!context.is_stale());
                Ok(())
            }
        })
        .lock_time(Duration::from_millis(300))
        .renew_lock()
    };
    let first = Jobs::new(db.clone()).with_config(fast_config()).job(renewed());
    let scheduler = first.scheduler();
    let first = first.start();
    let second = Jobs::new(db.clone()).with_config(fast_config()).job(renewed()).start();

    scheduler.schedule(&Renewed {}, ScheduleOptions::new()).await.unwrap();
    wait_until(async || find_one(&records(&db), by_name("renewed")).await.is_none()).await;
    first.stop().await;
    second.stop().await;

    assert_eq!(runs.load(Ordering::SeqCst), 1);
    let executions = find_all(&history(&db), by_name("renewed")).await;
    assert_eq!(executions.len(), 1);
    assert_eq!(executions[0].get_str("status").unwrap(), "success");
    db.drop().await.unwrap();
}

struct SetOnDrop(Arc<AtomicBool>);

impl Drop for SetOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

/// A job with `renew_lock` whose lock another execution took is cancelled, and the job runs
/// again once that lock expires.
#[tokio::test]
async fn renewing_jobs_are_cancelled_once_their_lock_is_stolen() {
    let db = test_db("renew_lock_stolen").await;
    let started = Arc::new(tokio::sync::Notify::new());
    let cancelled = Arc::new(AtomicBool::new(false));
    let (job_started, job_cancelled) = (started.clone(), cancelled.clone());
    let stolen = EventJob::new(move |_: Stolen, context| {
        let (started, cancelled) = (job_started.clone(), job_cancelled.clone());
        async move {
            if context.tries() > 1 {
                return Ok(());
            }
            let _cancelled = SetOnDrop(cancelled);
            started.notify_one();
            std::future::pending::<()>().await;
            Ok(())
        }
    })
    .lock_time(Duration::from_millis(300))
    .renew_lock();
    let jobs = Jobs::new(db.clone()).with_config(fast_config()).job(stolen);
    let scheduler = jobs.scheduler();
    let handle = jobs.start();

    scheduler.schedule(&Stolen {}, ScheduleOptions::new()).await.unwrap();
    started.notified().await;
    records(&db).update_one(by_name("stolen"), doc! {"$set": {"lockId": "other"}}).await.unwrap();
    wait_until(async || cancelled.load(Ordering::SeqCst)).await;
    wait_until(async || find_one(&records(&db), by_name("stolen")).await.is_none()).await;
    handle.stop().await;

    let mut statuses: Vec<_> = find_all(&history(&db), by_name("stolen"))
        .await
        .iter()
        .map(|execution| execution.get_str("status").unwrap().to_string())
        .collect();
    statuses.sort();
    assert_eq!(statuses, ["stale", "success"]);
    db.drop().await.unwrap();
}

#[tokio::test]
async fn scheduler_adjusts_queued_events() {
    let db = test_db("adjust_queued").await;
    let scheduler = Jobs::new(db.clone()).scheduler();
    let later = DateTime::from_millis(DateTime::now().timestamp_millis() + 3_600_000);
    let options = ScheduleOptions::new().run_at(later).unique_identifier("a");
    scheduler.schedule(&Adjusted {}, options).await.unwrap();

    let now = DateTime::now();
    assert!(scheduler.advance_pending::<Adjusted>("a", now).await.unwrap());
    let record = find_one(&records(&db), by_name("adjusted")).await.unwrap();
    assert_eq!(*record.get_datetime("nextRunAt").unwrap(), now);
    assert!(!scheduler.remove_exhausted::<Adjusted>("a").await.unwrap());

    records(&db).update_one(by_name("adjusted"), doc! {"$set": {"status": "maxTriesReached"}}).await.unwrap();
    assert!(!scheduler.advance_pending::<Adjusted>("a", DateTime::from_millis(0)).await.unwrap());
    assert!(scheduler.remove_exhausted::<Adjusted>("a").await.unwrap());
    assert!(find_one(&records(&db), by_name("adjusted")).await.is_none());
    db.drop().await.unwrap();
}

#[tokio::test]
async fn stop_waits_for_running_executions_and_respects_capacity() {
    let db = test_db("stop").await;
    let running = counter();
    let max_running = counter();
    let finished = counter();
    let (job_running, job_max, job_finished) =
        (running.clone(), max_running.clone(), finished.clone());
    let slow = EventJob::new(move |_: Slow, _| {
        let (running, max_running, finished) =
            (job_running.clone(), job_max.clone(), job_finished.clone());
        async move {
            let now = running.fetch_add(1, Ordering::SeqCst) + 1;
            max_running.fetch_max(now, Ordering::SeqCst);
            tokio::time::sleep(Duration::from_millis(200)).await;
            running.fetch_sub(1, Ordering::SeqCst);
            finished.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
    })
    .max_parallel_executions(2);
    let jobs = Jobs::new(db.clone()).with_config(fast_config()).job(slow);
    let scheduler = jobs.scheduler();
    let events = (0..5).map(|_| (Slow {}, ScheduleOptions::new()));
    scheduler.schedule_many(events).await;

    let handle = jobs.start();
    wait_until(async || running.load(Ordering::SeqCst) == 2).await;
    assert_eq!(handle.running_executions(), 2);
    handle.stop().await;

    assert_eq!(max_running.load(Ordering::SeqCst), 2);
    assert_eq!(finished.load(Ordering::SeqCst), 2);
    assert_eq!(find_all(&records(&db), by_name("slow")).await.len(), 3);
    db.drop().await.unwrap();
}

#[derive(Serialize, Deserialize)]
struct SlowPool {}

impl Job for SlowPool {
    const NAME: &'static str = "slowPool";
}

#[derive(Serialize, Deserialize)]
struct QuickPool {}

impl Job for QuickPool {
    const NAME: &'static str = "quickPool";
}

/// Separate pools on one database: a long job in one doesn't take the worker of the other.
#[tokio::test]
async fn pools_claim_their_own_jobs_with_their_own_workers() {
    let db = test_db("pools").await;
    let release = Arc::new(tokio::sync::Notify::new());
    let slow_release = release.clone();
    let slow = EventJob::new(move |_: SlowPool, _| {
        let release = slow_release.clone();
        async move {
            release.notified().await;
            Ok(())
        }
    });
    let quick_runs = counter();
    let runs = quick_runs.clone();
    let quick = EventJob::new(move |_: QuickPool, _| {
        let runs = runs.clone();
        async move {
            runs.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
    });
    let one_worker = || JobsConfig { workers_count: 1, ..fast_config() };
    let slow_pool = Jobs::new(db.clone()).with_config(one_worker()).job(slow);
    let quick_pool = Jobs::new(db.clone()).with_config(one_worker()).job(quick);
    let scheduler = slow_pool.scheduler();
    let slow_handle = slow_pool.start();
    let quick_handle = quick_pool.start();

    scheduler.schedule(&SlowPool {}, ScheduleOptions::new()).await.unwrap();
    wait_until(async || slow_handle.running_executions() == 1).await;
    scheduler.schedule(&QuickPool {}, ScheduleOptions::new()).await.unwrap();
    // The quick job ran while the slow one still held the only worker of its pool.
    wait_until(async || quick_runs.load(Ordering::SeqCst) == 1).await;
    assert_eq!(slow_handle.running_executions(), 1);

    release.notify_one();
    slow_handle.stop().await;
    quick_handle.stop().await;
    db.drop().await.unwrap();
}

#[derive(Serialize, Deserialize)]
struct WrappedEvent {}

impl Job for WrappedEvent {
    const NAME: &'static str = "wrappedEvent";
}

tokio::task_local! {
    static TRACKED_JOB: String;
}

/// `Jobs::around` wraps both recurrent and event jobs in the same tokio task that polls the
/// handler (verified with `tokio::task_local!`), and multiple hooks compose outermost-last.
#[tokio::test]
async fn around_wraps_recurrent_and_event_jobs_in_the_same_task() {
    let db = test_db("around").await;
    let trace = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));

    let recurrent_trace = trace.clone();
    let recurrent = RecurrentJob::every("wrappedTick", Duration::from_secs(60), move |_| {
        let trace = recurrent_trace.clone();
        async move {
            let label = TRACKED_JOB.try_with(Clone::clone).unwrap_or_default();
            trace.lock().unwrap().push(format!("body:{label}"));
            Ok(doc! {"from": label})
        }
    });

    let event_trace = trace.clone();
    let event = EventJob::new(move |_: WrappedEvent, _| {
        let trace = event_trace.clone();
        async move {
            let label = TRACKED_JOB.try_with(Clone::clone).unwrap_or_default();
            trace.lock().unwrap().push(format!("body:{label}"));
            Err::<(), Error>(Error::internal(format!("boom:{label}")))
        }
    });

    let inner_trace = trace.clone();
    let outer_trace = trace.clone();
    let jobs = Jobs::new(db.clone())
        .with_config(fast_config())
        .job(recurrent)
        .job(event)
        .around(move |name, run| {
            let trace = inner_trace.clone();
            let label = format!("job {name}");
            Box::pin(TRACKED_JOB.scope(label.clone(), async move {
                trace.lock().unwrap().push(format!("inner:enter:{label}"));
                let result = run.await;
                trace.lock().unwrap().push(format!("inner:exit:{label}"));
                result
            }))
        })
        .around(move |name, run| {
            let trace = outer_trace.clone();
            let name = name.to_string();
            Box::pin(async move {
                trace.lock().unwrap().push(format!("outer:enter:{name}"));
                let result = run.await;
                trace.lock().unwrap().push(format!("outer:exit:{name}"));
                result
            })
        });

    let scheduler = jobs.scheduler();
    let handle = jobs.start();
    scheduler.schedule(&WrappedEvent {}, ScheduleOptions::new()).await.unwrap();
    wait_until(async || {
        find_all(&history(&db), by_name("wrappedTick")).await.len() == 1
            && find_all(&history(&db), by_name("wrappedEvent")).await.len() == 1
    })
    .await;
    handle.stop().await;

    let tick_exec = find_one(&history(&db), by_name("wrappedTick")).await.unwrap();
    assert_eq!(tick_exec.get_str("status").unwrap(), "success");
    assert_eq!(tick_exec.get_document("result").unwrap(), &doc! {"from": "job wrappedTick"});

    let event_exec = find_one(&history(&db), by_name("wrappedEvent")).await.unwrap();
    assert_eq!(event_exec.get_str("status").unwrap(), "error");
    assert_eq!(event_exec.get_str("errorMessage").unwrap(), "boom:job wrappedEvent");

    let entries = trace.lock().unwrap().clone();
    for name in ["wrappedTick", "wrappedEvent"] {
        let filtered: Vec<&str> = entries
            .iter()
            .filter(|entry| entry.ends_with(name))
            .map(String::as_str)
            .collect();
        assert_eq!(
            filtered,
            vec![
                format!("outer:enter:{name}").as_str(),
                format!("inner:enter:job {name}").as_str(),
                format!("body:job {name}").as_str(),
                format!("inner:exit:job {name}").as_str(),
                format!("outer:exit:{name}").as_str(),
            ],
        );
    }

    db.drop().await.unwrap();
}
