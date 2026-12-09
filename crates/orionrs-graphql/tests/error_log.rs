#![allow(clippy::unused_async, reason = "async-graphql resolvers must be async")]
#![allow(clippy::unwrap_used, reason = "a test")]
//! Its own binary: a `tracing` subscriber set for one test can miss events while other tests run
//! on other threads.
//!
//! Resolver errors are logged with the resolver's name, like `@orion-js/graphql`, which log
//! alarms look for. An alias in the query doesn't change it.

use std::io::Write;
use std::sync::{Arc, Mutex};

use async_graphql::{EmptyMutation, EmptySubscription, Object};
use orionrs_core::Error;

struct Query;

#[Object]
impl Query {
    async fn request_login_code(&self) -> Result<Option<bool>, Error> {
        Err(Error::user("userNotFound", "User not found"))
    }

    async fn user(&self) -> Option<User> {
        Some(User)
    }
}

struct User;

#[Object]
impl User {
    async fn roles(&self) -> Result<Option<Vec<String>>, Error> {
        Err(Error::internal("roles are broken"))
    }
}

#[derive(Clone, Default)]
struct Logs(Arc<Mutex<Vec<u8>>>);

impl Write for Logs {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[tokio::test]
async fn logs_the_resolver_like_orionjs() {
    let logs = Logs::default();
    let writer = logs.clone();
    let subscriber = tracing_subscriber::fmt().with_ansi(false).with_writer(move || writer.clone()).finish();
    let _guard = tracing::subscriber::set_default(subscriber);

    let schema = orionrs_graphql::schema(Query, EmptyMutation, EmptySubscription).finish();
    let response = schema.execute("{ token: requestLoginCode account: user { list: roles } }").await;
    assert_eq!(response.errors.len(), 2);

    let logs = String::from_utf8(logs.0.lock().unwrap().clone()).unwrap();
    let root = logs.lines().find(|line| line.contains("requestLoginCode")).unwrap();
    assert!(root.contains("Error in resolver \"requestLoginCode\""), "{root}");
    assert!(root.contains("userNotFound") && root.contains("resolver=\"requestLoginCode\""), "{root}");
    // Not a `message` field: the JSON logs would take it as the message instead of the text.
    assert!(root.contains("error=\"User not found\"") && !root.contains("message="), "{root}");
    let model = logs.lines().find(|line| line.contains("\"roles\"")).unwrap();
    assert!(model.contains("Error in resolver \"roles\" of model \"User\""), "{model}");
    assert!(model.contains("roles are broken"), "{model}");
}
