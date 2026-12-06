//! The base of orionrs, shared by the host and its controllers (`orionrs-jobs`,
//! `orionrs-echoes`): the error type, the request extractors and the Orionjs (Node) worker.

mod error;
pub mod extract;
pub mod node;

pub use error::{Error, Result, ResultExt};
