//! Migrations like `@orion-js/migrations`: the same `orionjsRunMigrations` job and the same
//! `orionjs.migrations` ledger, so a service moved to Rust doesn't run again what its Orionjs
//! version already ran.

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use orionrs_core::{Result, ResultExt};
use orionrs_mongo::bson::{DateTime, Document, doc};
use orionrs_mongo::mongodb::{Collection, Database};

use crate::context::JobContext;
use crate::definition::{BoxFuture, JobDefinition, RecurrentJob};

/// The job of `loadMigrations`, every 30 seconds with a 20 minute lock.
const JOB_NAME: &str = "orionjsRunMigrations";
const RUN_EVERY: Duration = Duration::from_secs(30);
const LOCK_TIME: Duration = Duration::from_secs(20 * 60);
const LEDGER: &str = "orionjs.migrations";

type MigrationFn = Arc<dyn Fn(JobContext) -> BoxFuture<Result<()>> + Send + Sync>;

/// The migrations of a service, in the order they run (`loadMigrations([...])` in JS). Add it
/// to [`crate::Jobs`] like any job:
///
/// ```no_run
/// # fn run(db: orionrs_mongo::mongodb::Database) {
/// use orionrs_core::ResultExt;
/// use orionrs_jobs::{Jobs, Migrations};
/// use orionrs_mongo::bson::{Document, doc};
///
/// let users = db.collection::<Document>("users");
/// let migrations = Migrations::new(&db)
///     // The `name` of its `@MigrationService` in JS.
///     .migration("addUserRoles", move |_context| {
///         let users = users.clone();
///         async move {
///             users.update_many(doc! {}, doc! {"$set": {"roles": []}}).await.internal()?;
///             Ok(())
///         }
///     });
/// let jobs = Jobs::new(db).job(migrations);
/// # }
/// ```
///
/// Every 30 seconds the `orionjsRunMigrations` job runs, in order, each migration whose name is
/// not in `orionjs.migrations` yet, and records it there after it succeeds. A migration that
/// fails stops the run; it and the ones after it run again on the next one. Migrations already
/// recorded by the Orionjs version of the service are skipped, so list only the names to run
/// from Rust (keeping the names they have in JS). While the Orionjs app runs as a worker, this
/// job replaces the app's, so list here every migration still to run.
#[derive(Clone)]
pub struct Migrations {
    ledger: Collection<Document>,
    list: Vec<(String, MigrationFn)>,
    run_every: Duration,
}

impl std::fmt::Debug for Migrations {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let names: Vec<&str> = self.list.iter().map(|(name, _)| name.as_str()).collect();
        formatter.debug_struct("Migrations").field("migrations", &names).finish_non_exhaustive()
    }
}

impl Migrations {
    /// The migrations recorded in `db`'s `orionjs.migrations`.
    pub fn new(db: &Database) -> Self {
        Self { ledger: db.collection(LEDGER), list: Vec::new(), run_every: RUN_EVERY }
    }

    /// Adds a migration after the ones added before. `name` is the `name` of its
    /// `@MigrationService` in JS. Extend the job's 20 minute lock with
    /// [`JobContext::extend_lock_time`] for longer migrations.
    pub fn migration<F, Fut>(mut self, name: impl Into<String>, migration: F) -> Self
    where
        F: Fn(JobContext) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<()>> + Send + 'static,
    {
        self.list.push((name.into(), Arc::new(move |context| Box::pin(migration(context)))));
        self
    }

    /// How often the job looks for migrations to run. Defaults to 30 seconds, like JS.
    pub fn run_every(mut self, interval: Duration) -> Self {
        self.run_every = interval;
        self
    }

    /// Runs, in order, the migrations not recorded yet, like `runMigrations` in JS.
    async fn run_pending(&self, context: &JobContext) -> Result<()> {
        while let Some((name, migration)) = self.next_migration().await? {
            tracing::info!(name, "[orionjs/migrations] Running migration...");
            if let Err(error) = migration(context.clone()).await {
                tracing::error!(%error, "[orionjs/migrations] Error running migration");
                return Err(error);
            }
            tracing::info!(name, "[orionjs/migrations] Migration executed correctly");
            // `insertOne` of the JS `MigrationsRepo`, whose ids are `typedId('scnmg')`.
            let id = orionrs_mongo::typed_id("scnmg");
            let record = doc! {"_id": id, "name": name, "completedAt": DateTime::now()};
            self.ledger.insert_one(record).await.internal()?;
        }
        Ok(())
    }

    /// The first migration whose name isn't in the ledger.
    async fn next_migration(&self) -> Result<Option<(&str, &MigrationFn)>> {
        let names = self.ledger.distinct("name", doc! {}).await.internal()?;
        let completed: Vec<&str> = names.iter().filter_map(|name| name.as_str()).collect();
        let next = self.list.iter().find(|(name, _)| !completed.contains(&name.as_str()));
        Ok(next.map(|(name, migration)| (name.as_str(), migration)))
    }
}

impl From<Migrations> for JobDefinition {
    fn from(migrations: Migrations) -> Self {
        let run_every = migrations.run_every;
        let migrations = Arc::new(migrations);
        let job = RecurrentJob::every(JOB_NAME, run_every, move |context: JobContext| {
            let migrations = migrations.clone();
            async move { migrations.run_pending(&context).await }
        });
        job.lock_time(LOCK_TIME).into()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::time::Duration;

    use orionrs_mongo::bson::{Document, doc};

    use super::Migrations;
    use crate::test_support::{test_db, wait_until};
    use crate::{Jobs, JobsConfig};

    #[tokio::test]
    async fn runs_pending_migrations_in_order_like_orionjs() {
        let db = test_db("migrations").await;
        let ledger = db.collection::<Document>("orionjs.migrations");
        let from_js = doc! {"_id": "scnmg-js", "name": "ranInJs", "completedAt": orionrs_mongo::bson::DateTime::now()};
        ledger.insert_one(from_js).await.unwrap();
        let ran = std::sync::Arc::new(Mutex::new(Vec::new()));
        let fail_once = std::sync::Arc::new(Mutex::new(true));
        let migration = |name: &'static str| {
            let ran = ran.clone();
            let fail_once = fail_once.clone();
            move |_context| {
                let ran = ran.clone();
                let fail_once = fail_once.clone();
                async move {
                    if name == "second" && std::mem::replace(&mut *fail_once.lock().unwrap(), false) {
                        return Err(orionrs_core::Error::internal("boom"));
                    }
                    ran.lock().unwrap().push(name);
                    Ok(())
                }
            }
        };
        let migrations = Migrations::new(&db)
            .migration("ranInJs", migration("ranInJs"))
            .migration("first", migration("first"))
            .migration("second", migration("second"))
            .migration("third", migration("third"))
            .run_every(Duration::from_millis(50));
        let config = JobsConfig { poll_interval: Duration::from_millis(20), ..Default::default() };
        let handle = Jobs::new(db.clone()).with_config(config).job(migrations).start(None);
        wait_until(async || ledger.count_documents(doc! {}).await.unwrap() == 4).await;
        handle.stop().await;

        // `second` failed once: the run stopped and the next one ran it and `third`.
        assert_eq!(*ran.lock().unwrap(), ["first", "second", "third"]);
        let record = ledger.find_one(doc! {"name": "first"}).await.unwrap().unwrap();
        assert!(record.get_str("_id").unwrap().starts_with("scnmg-"));
        assert!(record.get_datetime("completedAt").is_ok());
        let job = crate::test_support::find_one(&db, doc! {"jobName": "orionjsRunMigrations"}).await.unwrap();
        assert_eq!(job.get_str("type").unwrap(), "recurrent");
        db.drop().await.unwrap();
    }
}
