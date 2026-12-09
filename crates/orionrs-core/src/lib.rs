//! The base of orionrs, shared by the app and its controllers (`orionrs-jobs`,
//! `orionrs-echoes`): the error type, the request extractors and validation.

mod error;
pub mod extract;
pub mod js;
mod response;
mod shutdown;
pub mod validation;

pub use error::{Error, Result, ResultExt, ValidationCode};
pub use response::json_response;
pub use shutdown::{Connection, Shutdown};
pub use validation::Validator;
