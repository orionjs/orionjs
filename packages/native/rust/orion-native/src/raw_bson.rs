use std::ops::Deref;

/// Documents read straight from Mongo with `find(query, {raw: true})`.
///
/// The BSON buffers are decoded on the thread pool, so the JS thread never
/// turns them into objects. Use it like a `Vec<T>`.
#[derive(Debug, Clone, PartialEq)]
pub struct RawBsonList<T>(pub(crate) Vec<T>);

impl<T> RawBsonList<T> {
  pub fn into_vec(self) -> Vec<T> {
    self.0
  }
}

impl<T> Deref for RawBsonList<T> {
  type Target = [T];
  fn deref(&self) -> &[T] {
    &self.0
  }
}

impl<T> IntoIterator for RawBsonList<T> {
  type Item = T;
  type IntoIter = std::vec::IntoIter<T>;
  fn into_iter(self) -> Self::IntoIter {
    self.0.into_iter()
  }
}

impl<'a, T> IntoIterator for &'a RawBsonList<T> {
  type Item = &'a T;
  type IntoIter = std::slice::Iter<'a, T>;
  fn into_iter(self) -> Self::IntoIter {
    self.0.iter()
  }
}
