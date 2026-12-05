#![allow(dead_code)]

use std::future::Future;
use std::time::Duration;

use orionrs_pulse::ConnectOptions;
use orionrs_pulse::mongodb::{Client, Database};

pub const MONGO_URL: &str = "mongodb://localhost:3003/?directConnection=true";

/// A fresh `orionrs_test_pulse_*` database on the shared local replica set.
pub struct TestDatabase {
    pub name: String,
    pub database: Database,
}

impl TestDatabase {
    pub async fn new(label: &str) -> Self {
        let client = Client::with_uri_str(MONGO_URL).await.expect("MongoDB at localhost:3003");
        let name = format!("orionrs_test_pulse_{label}_{}", &uuid_suffix());
        assert!(name.starts_with("orionrs_test_"));
        let database = client.database(&name);
        Self { name, database }
    }

    pub fn url(&self) -> String {
        format!("mongodb://localhost:3003/{}?directConnection=true", self.name)
    }

    /// Fast settings for tests.
    pub fn options(&self, group: &str) -> ConnectOptions {
        ConnectOptions::new(self.database.clone(), group)
            .poll_interval(Duration::from_millis(20))
            .lock_timeout(Duration::from_millis(1000))
            .discovery_lock_timeout(Duration::from_millis(500))
    }

    pub async fn drop(self) {
        assert!(self.name.starts_with("orionrs_test_"));
        self.database.drop().await.expect("drop test database");
    }
}

fn uuid_suffix() -> String {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    format!("{:x}{:x}", nanos, std::process::id())
}

pub async fn wait_for<F, Fut>(timeout: Duration, mut condition: F) -> bool
where
    F: FnMut() -> Fut,
    Fut: Future<Output = bool>,
{
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        if condition().await {
            return true;
        }
        if tokio::time::Instant::now() >= deadline {
            return false;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}
