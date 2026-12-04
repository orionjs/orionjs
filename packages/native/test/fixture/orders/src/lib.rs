//! The `orders` library of the test fixture.

use orion_native::prelude::*;

#[model]
pub struct Line {
  pub sku: String,
  pub qty: u32,
  pub price: f64,
}

#[model]
pub struct Order {
  pub _id: String,
  pub created_at: DateTime,
  pub updated_at: Option<DateTime>,
  pub discount: Option<f64>,
  pub total: f64,
  pub lines: Vec<Line>,
  pub tags: Vec<String>,
}

#[model]
pub struct Summary {
  pub count: u32,
  pub total: f64,
  pub latest_at: Option<DateTime>,
}

#[model]
pub struct Batch {
  pub orders: Vec<Order>,
}

/// A large collection nested in a plain param: accepted, but warned about.
#[export]
pub fn count_batch(batch: Batch) -> u32 {
  batch.orders.len() as u32
}

#[export]
pub fn price_orders(orders: Vec<Order>, rate: f64) -> Result<Vec<Order>> {
  if rate < 0.0 {
    return Err(NativeError::validation([("rate", "mustBePositive")]));
  }
  Ok(orders.into_iter().map(|order| price(order, rate)).collect())
}

fn price(mut order: Order, rate: f64) -> Order {
  let subtotal: f64 = order.lines.iter().map(|line| line.price * line.qty as f64).sum();
  order.total = subtotal * (1.0 + rate) - order.discount.unwrap_or(0.0);
  order
}

#[export]
pub fn echo_orders(orders: Vec<Order>) -> Vec<Order> {
  orders
}

#[export]
pub fn summarize(orders: RawBsonList<Order>) -> Summary {
  Summary {
    count: orders.len() as u32,
    total: orders.iter().map(|order| order.total).sum(),
    latest_at: orders.iter().map(|order| order.created_at).max(),
  }
}

