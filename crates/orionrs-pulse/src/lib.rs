//! A Rust port of `@orion-js/pulse`: distributed, recoverable pub/sub backed by MongoDB.
//!
//! It uses the same collections, documents, indexes, leases and delivery states as the JS
//! package, so JS and Rust publishers and consumers (even in the same consumer group) can
//! run side by side, for example during a rolling deploy.
//!
//! ```no_run
//! # async fn run(database: mongodb::Database) -> orionrs_pulse::Result<()> {
//! use orionrs_pulse::{ConnectOptions, Pulse, SubscribeOptions};
//!
//! let pulse = Pulse::connect(ConnectOptions::new(database, "billing")).await?;
//! pulse
//!     .subscribe("invoice.created", SubscribeOptions::default(), |event| async move {
//!         let data: serde_json::Value = event.data_as()?;
//!         println!("{} {data}", event.id);
//!         Ok::<_, orionrs_pulse::HandlerError>(())
//!     })
//!     .await?;
//! pulse.publish("invoice.created", serde_json::json!({"params": {"id": 1}})).await?;
//! pulse.close().await;
//! # Ok(()) }
//! ```

mod commands;
mod coordinator;
mod discovery;
mod documents;
mod error;
mod event;
mod execution;
mod finish;
mod heartbeat;
mod indexes;
mod leases;
mod maintenance;
mod options;
mod pulse;
mod state;
mod subscription;

pub use error::{HandlerError, PulseError, Result};
pub use event::{PublishedEvent, ReceivedEvent, SubscriptionInfo};
pub use options::{ConnectOptions, DeliveryMode, ErrorHandler, OffsetReset, ReceiverMode, SubscribeOptions};
pub use pulse::{Pulse, Subscription, connect};
pub use {mongodb, mongodb::bson};
