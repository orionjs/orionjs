use crate::{Bytes, DateTime};
use std::collections::{BTreeMap, HashMap};

/// Types that can cross the Rust/JS boundary, with their TypeScript spelling.
///
/// 64-bit integers are deliberately missing: JS numbers can't hold them exactly.
#[diagnostic::on_unimplemented(
  message = "`{Self}` cannot cross the Rust/JS boundary in orion-native",
  note = "use i32/u32/f64 for numbers (64-bit integers are not supported), DateTime for dates, Bytes for binary data, or a #[orion_native::model] struct"
)]
pub trait TsType {
  fn ts() -> String;
}

macro_rules! ts_primitive {
  ($ts:literal: $($ty:ty),+) => {
    $(impl TsType for $ty {
      fn ts() -> String { $ts.to_string() }
    })+
  };
}

ts_primitive!("number": f32, f64, i8, i16, i32, u8, u16, u32);
ts_primitive!("string": String);
ts_primitive!("boolean": bool);
ts_primitive!("Date": DateTime);
ts_primitive!("Uint8Array": Bytes);
ts_primitive!("void": ());

fn wrap_if_union(ts: String) -> String {
  if ts.contains(' ') {
    return format!("({ts})");
  }
  ts
}

impl<T: TsType> TsType for Vec<T> {
  fn ts() -> String {
    format!("{}[]", wrap_if_union(T::ts()))
  }
}

impl<T: TsType> TsType for Option<T> {
  fn ts() -> String {
    format!("{} | null", T::ts())
  }
}

impl<T: TsType> TsType for Box<T> {
  fn ts() -> String {
    T::ts()
  }
}

impl<T: TsType> TsType for HashMap<String, T> {
  fn ts() -> String {
    format!("Record<string, {}>", T::ts())
  }
}

impl<T: TsType> TsType for BTreeMap<String, T> {
  fn ts() -> String {
    format!("Record<string, {}>", T::ts())
  }
}
