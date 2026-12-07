//! The `serialize-javascript` wire format of echoes requests: `serializedParams` in the
//! request body and `result` in the response.

mod date;
mod decode;
mod parse;
mod serialize;

pub use date::{parse_iso_string, to_iso_string};
pub(crate) use decode::from_js_bson;
pub use parse::{ParseError, parse};
pub use serialize::serialize;
