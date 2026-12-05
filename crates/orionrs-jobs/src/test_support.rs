//! Helpers for the unit tests that need the crate internals.

use std::time::Duration;

use orionrs_mongo::bson::Document;
use orionrs_mongo::mongodb::{Client, Database};

const MONGO_URL: &str = "mongodb://localhost:3003/?directConnection=true";

/// A fresh `orionrs_test_jobs_unit_{name}` database. Only these databases are ever dropped.
pub(crate) async fn test_db(name: &str) -> Database {
    let client = Client::with_uri_str(MONGO_URL).await.expect("MongoDB at localhost:3003");
    let db = client.database(&format!("orionrs_test_jobs_unit_{name}"));
    assert!(db.name().starts_with("orionrs_test_"));
    db.drop().await.unwrap();
    db
}

pub(crate) async fn wait_until<F: AsyncFnMut() -> bool>(mut check: F) {
    let started = std::time::Instant::now();
    while !check().await {
        assert!(started.elapsed() < Duration::from_secs(15), "Timed out waiting for condition");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

pub(crate) async fn find_one(db: &Database, filter: Document) -> Option<Document> {
    db.collection::<Document>(crate::repo::RECORDS_COLLECTION).find_one(filter).await.unwrap()
}
