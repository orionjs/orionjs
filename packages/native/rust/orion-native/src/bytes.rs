use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::ops::Deref;

/// Raw bytes. As an export param or return it skips MessagePack entirely
/// (a JS `Buffer`/`Uint8Array` is passed through). Inside a model it is a
/// MessagePack `bin` value.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Bytes(pub Vec<u8>);

impl Deref for Bytes {
  type Target = [u8];
  fn deref(&self) -> &[u8] {
    &self.0
  }
}

impl From<Vec<u8>> for Bytes {
  fn from(value: Vec<u8>) -> Self {
    Self(value)
  }
}

impl Serialize for Bytes {
  fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_bytes(&self.0)
  }
}

impl<'de> Deserialize<'de> for Bytes {
  fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
    let buf = serde_bytes::ByteBuf::deserialize(deserializer)?;
    Ok(Self(buf.into_vec()))
  }
}
