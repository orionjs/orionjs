//! Fixtures are written by the JS implementation (tests/generate-fixtures.ts).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use orionrs_env::{Env, Error};

fn fixture(name: &str) -> (String, String) {
    let directory = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures");
    let read = |extension: &str| {
        std::fs::read_to_string(format!("{directory}/{name}.{extension}")).unwrap()
    };
    (read("yml"), read("key"))
}

fn assert_reads_fixture(name: &str) {
    let (yaml, key) = fixture(name);
    let env = Env::from_yaml(&yaml, Some(&key)).unwrap();
    assert_eq!(env.var("api_secret"), Some("sk_live_ñandú 🔐"));
    assert_eq!(env.var("jwt_secret"), Some("a".repeat(300).as_str()));
    assert_eq!(env.var("http_port"), Some("3010"));
    assert_eq!(env.var("debug"), Some("true"));
    assert_eq!(env.get("mongo_url", "MONGO_URL").as_deref(), Some("mongodb://localhost:3003/example"));
}

#[test]
fn reads_post_quantum_env_files() {
    assert_reads_fixture("post-quantum");
}

#[test]
fn reads_legacy_env_files() {
    assert_reads_fixture("legacy");
}

#[test]
fn rejects_the_wrong_key() {
    let (yaml, _) = fixture("post-quantum");
    let (other_yaml, _) = fixture("legacy");
    let (_, legacy_key) = fixture("legacy");
    let wrong_pq_key = "pq1:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=";
    assert!(matches!(Env::from_yaml(&yaml, Some(wrong_pq_key)), Err(Error::WrongKey(_))));
    assert!(matches!(Env::from_yaml(&yaml, Some(&legacy_key)), Err(Error::SchemeMismatch)));
    assert!(matches!(Env::from_yaml(&other_yaml, None), Err(Error::MissingSecretKey)));
}
