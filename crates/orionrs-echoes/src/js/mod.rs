//! The `serialize-javascript` wire format of echoes requests: `serializedParams` in the
//! request body and `result` in the response.

mod date;
mod decode;
mod parse;
mod serialize;
mod to_bson;
mod to_js;

pub use date::{parse_iso_string, to_iso_string};
pub use decode::from_js_bson;
pub use parse::{ParseError, parse};
pub use serialize::serialize;
pub use to_js::{ToJsError, to_js_string};
pub(crate) use to_bson::to_js_bson;
pub(crate) use to_js::result_body;
