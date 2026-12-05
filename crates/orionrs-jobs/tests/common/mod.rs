#![allow(dead_code)]

use std::time::Duration;

use orionrs_mongo::bson::{Document, doc};
use orionrs_mongo::mongodb::{Client, Collection, Database};

pub const MONGO_URL: &str = "mongodb://localhost:3003/?directConnection=true";

/// A fresh `orionrs_test_jobs_{name}` database. Only these databases are ever dropped.
pub async fn test_db(name: &str) -> Database {
    let client = Client::with_uri_str(MONGO_URL).await.expect("MongoDB at localhost:3003");
    let db = client.database(&format!("orionrs_test_jobs_{name}"));
    assert!(db.name().starts_with("orionrs_test_"));
    db.drop().await.unwrap();
    db
}

pub fn records(db: &Database) -> Collection<Document> {
    db.collection("orionjs.jobs_dogs_records")
}

pub fn history(db: &Database) -> Collection<Document> {
    db.collection("orionjs.jobs_dogs_history")
}

pub async fn wait_until<F: AsyncFnMut() -> bool>(mut check: F) {
    let started = std::time::Instant::now();
    while !check().await {
        assert!(started.elapsed() < Duration::from_secs(15), "Timed out waiting for condition");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

pub async fn find_all(collection: &Collection<Document>, filter: Document) -> Vec<Document> {
    let mut cursor = collection.find(filter).await.unwrap();
    let mut documents = Vec::new();
    while cursor.advance().await.unwrap() {
        documents.push(cursor.deserialize_current().unwrap());
    }
    documents
}

pub async fn find_one(collection: &Collection<Document>, filter: Document) -> Option<Document> {
    collection.find_one(filter).await.unwrap()
}

pub fn fast_config() -> orionrs_jobs::JobsConfig {
    orionrs_jobs::JobsConfig { poll_interval: Duration::from_millis(20), ..Default::default() }
}

pub fn by_name(name: &str) -> Document {
    doc! {"jobName": name}
}
