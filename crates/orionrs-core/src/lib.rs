//! The base of orionrs, shared by the host and its controllers (`orionrs-jobs`,
//! `orionrs-echoes`): the error type and the Orionjs (Node) worker.

mod error;
pub mod node;

pub use error::{Error, Result};
