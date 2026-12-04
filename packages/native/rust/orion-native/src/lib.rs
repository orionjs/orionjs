//! Call Rust from Orion.js apps.
//!
//! Every function marked with `#[orion_native::export]` becomes an async function in
//! TypeScript. Arguments and results travel as MessagePack over a hidden transport,
//! and the Rust code runs on a bounded thread pool, never on the JS thread.

mod bytes;
mod codec;
mod config;
mod datetime;
mod error;
mod raw_bson;
mod registry;
mod runtime;
mod ts;

pub use bytes::Bytes;
pub use datetime::DateTime;
pub use error::{NativeError, Result};
pub use orion_native_macros::{export, model};
pub use raw_bson::RawBsonList;
pub use ts::TsType;

pub mod prelude {
  pub use crate::{export, model, Bytes, DateTime, NativeError, RawBsonList, Result};
}

#[doc(hidden)]
pub mod __private {
  pub use crate::codec::{CallInput, CallOutput};
  pub use crate::registry::{ExportDef, ModelDef, ParamDef, ParamKind, ReturnDef, ReturnKind};
  pub use inventory;
  pub use serde;
}
