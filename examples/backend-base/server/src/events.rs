//! The events this host publishes or handles, shared with the Orionjs app by topic and params.

use orionrs::prelude::*;
use serde::{Deserialize, Serialize};

use crate::examples::Example;

/// Published by `POST /examples`, handled by the JS `ExampleEvents` echo.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExampleCreated {
    pub example_id: Id<Example>,
}

impl EchoEvent for ExampleCreated {
    const TOPIC: &'static str = "example.created";
}

/// Published by the JS processExample job, handled in Rust.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExampleProcessed {
    pub example_id: Id<Example>,
}

impl EchoEvent for ExampleProcessed {
    const TOPIC: &'static str = "example.processed";
}
