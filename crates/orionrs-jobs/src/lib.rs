//! Scheduled and event jobs for orionrs, a port of `@orion-js/dogs`.
//!
//! Jobs are claimed and locked here, in Rust, from the same MongoDB collections as dogs
//! (`orionjs.jobs_dogs_records` and `orionjs.jobs_dogs_history`) with the same claim
//! protocol, so v4 Node workers and Rust hosts can share them, and events scheduled from JS
//! (`job.schedule()`) run here. Jobs the Orionjs app defines and Rust doesn't are claimed by
//! Rust too and run in Node through its `jobs` host service. A job defined in both runs in
//! Rust.
//!
//! See [`Jobs`] for an example.

mod config;
mod context;
mod definition;
mod executor;
mod migrations;
mod node;
mod record;
mod repo;
mod scheduling;
#[cfg(test)]
mod test_support;
mod worker;

pub use config::{DEFAULT_MAX_TRIES_REACHED_RETENTION, JobsConfig};
pub use context::JobContext;
pub use definition::{EventJob, Job, JobDefinition, OnError, RecurrentJob};
pub use migrations::Migrations;
pub use record::{JobToRun, JobType};
pub use repo::{HISTORY_COLLECTION, RECORDS_COLLECTION};
pub use scheduling::{ScheduleManyResult, ScheduleOptions, Scheduler};
pub use worker::{Jobs, JobsHandle};
