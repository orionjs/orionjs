//! The `misc` library of the test fixture. Uses `orders` models directly.

use orion_native::prelude::*;
use orders::Order;

#[model]
pub struct Tiny {
  pub a: u32,
}

#[export]
pub fn add(a: f64, b: f64) -> f64 {
  a + b
}

#[export]
pub fn echo_tiny(items: Vec<Tiny>) -> Vec<Tiny> {
  items
}

#[export]
pub fn echo_optional(value: Option<f64>) -> Option<f64> {
  value
}

#[export]
pub fn checksum(data: Bytes) -> u32 {
  data.iter().fold(0u32, |sum, byte| sum.wrapping_mul(31).wrapping_add(*byte as u32))
}

#[export]
pub fn make_bytes(size: u32) -> Bytes {
  Bytes(vec![7; size as usize])
}

#[export]
pub fn fail_user(code: String) -> Result<()> {
  Err(NativeError::user(code, "Something the user can fix"))
}

#[export]
pub fn explode() -> u32 {
  panic!("boom")
}

#[export]
pub fn sleep_ms(ms: u32) {
  std::thread::sleep(std::time::Duration::from_millis(ms as u64));
}

/// A model from another library, used as a param and a return.
#[export]
pub fn first_order(orders: Vec<Order>) -> Option<Order> {
  orders.into_iter().next()
}

/// Same name as an export in `orders` would be fine: exports are keyed per library.
#[export]
pub fn echo_orders(count: u32) -> u32 {
  count
}
