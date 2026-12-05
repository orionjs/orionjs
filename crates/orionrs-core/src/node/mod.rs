//! The Orionjs (Node) app as a worker of the orionrs host.
//!
//! The host starts it with `ORION_HOST=rust` and `ORION_HOST_SOCKET`, so the app listens on a
//! private unix socket instead of the public port, and doesn't run job workers or event
//! consumers. Through that socket the host forwards the requests Rust doesn't handle and calls
//! host actions: `POST /__orion/host/<service>.<action>`, which run the jobs and echoes that are
//! still in JavaScript. `POST /__orion/host/manifest` long-polls what the app registered.

mod client;
mod process;
mod proxy;

pub use client::{Manifest, NodeClient, NodeError};
pub use process::{Node, NodeProcess};
