//! The base of orionrs, shared by the host and its controllers (`orionrs-jobs`,
//! `orionrs-echoes`): the error type, the request extractors, validation and the Orionjs (Node)
//! worker.

mod error;
pub mod extract;
pub mod js;
pub mod node;
mod response;
pub mod validation;

pub use error::{Error, Result, ResultExt, ValidationCode};
pub use response::json_response;
pub use validation::Validator;
