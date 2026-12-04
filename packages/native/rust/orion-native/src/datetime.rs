use serde::{de, Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;

/// A UTC instant with millisecond precision. It maps to a JS `Date`.
///
/// On the wire it is a MessagePack timestamp (ext -1). When decoding raw BSON
/// from Mongo it also accepts BSON datetimes, so one model works for both paths.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DateTime(i64);

const EXT_STRUCT: &str = rmp_serde::MSGPACK_EXT_STRUCT_NAME;
const TIMESTAMP_EXT: i8 = -1;

impl DateTime {
  pub fn from_millis(millis: i64) -> Self {
    Self(millis)
  }

  pub fn millis(&self) -> i64 {
    self.0
  }

  pub fn now() -> Self {
    let elapsed = std::time::SystemTime::now()
      .duration_since(std::time::UNIX_EPOCH)
      .unwrap_or_default();
    Self(elapsed.as_millis() as i64)
  }
}

/// Encodes the shortest MessagePack timestamp layout (32, 64 or 96 bits).
fn encode_timestamp(millis: i64) -> Vec<u8> {
  let secs = millis.div_euclid(1000);
  let nanos = (millis.rem_euclid(1000) * 1_000_000) as u32;
  let fits_64 = (0..(1i64 << 34)).contains(&secs);
  if !fits_64 {
    let mut bytes = nanos.to_be_bytes().to_vec();
    bytes.extend_from_slice(&secs.to_be_bytes());
    return bytes;
  }
  let packed = ((nanos as u64) << 34) | secs as u64;
  if packed >> 32 == 0 {
    return (packed as u32).to_be_bytes().to_vec();
  }
  packed.to_be_bytes().to_vec()
}

fn decode_timestamp(data: &[u8]) -> Option<i64> {
  let (secs, nanos) = match data.len() {
    4 => (u32::from_be_bytes(data.try_into().ok()?) as i64, 0u32),
    8 => {
      let packed = u64::from_be_bytes(data.try_into().ok()?);
      ((packed & ((1 << 34) - 1)) as i64, (packed >> 34) as u32)
    }
    12 => (
      i64::from_be_bytes(data[4..].try_into().ok()?),
      u32::from_be_bytes(data[..4].try_into().ok()?),
    ),
    _ => return None,
  };
  Some(secs * 1000 + (nanos / 1_000_000) as i64)
}

impl Serialize for DateTime {
  fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
    let data = serde_bytes::ByteBuf::from(encode_timestamp(self.0));
    serializer.serialize_newtype_struct(EXT_STRUCT, &(TIMESTAMP_EXT, data))
  }
}

struct DateTimeVisitor;

impl<'de> de::Visitor<'de> for DateTimeVisitor {
  type Value = DateTime;

  fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
    f.write_str("a Date")
  }

  fn visit_newtype_struct<D: Deserializer<'de>>(self, d: D) -> Result<DateTime, D::Error> {
    d.deserialize_any(DateTimeVisitor)
  }

  // MessagePack ext values reach serde as a (tag, bytes) sequence.
  fn visit_seq<A: de::SeqAccess<'de>>(self, mut seq: A) -> Result<DateTime, A::Error> {
    let tag: i8 = seq.next_element()?.ok_or_else(|| de::Error::custom("missing ext tag"))?;
    let data: serde_bytes::ByteBuf =
      seq.next_element()?.ok_or_else(|| de::Error::custom("missing ext data"))?;
    if tag != TIMESTAMP_EXT {
      return Err(de::Error::custom("expected a Date"));
    }
    let millis = decode_timestamp(&data).ok_or_else(|| de::Error::custom("invalid Date"))?;
    Ok(DateTime(millis))
  }

  // BSON datetimes reach serde as {"$date": {"$numberLong": "..."}}.
  fn visit_map<A: de::MapAccess<'de>>(self, mut map: A) -> Result<DateTime, A::Error> {
    let deserializer = de::value::MapAccessDeserializer::new(&mut map);
    let date = bson::DateTime::deserialize(deserializer)?;
    Ok(DateTime(date.timestamp_millis()))
  }
}

impl<'de> Deserialize<'de> for DateTime {
  fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
    deserializer.deserialize_any(DateTimeVisitor)
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn roundtrips_all_timestamp_layouts() {
    let inputs = [0, 1_000, 1_700_000_000_123, -1, -62_135_596_800_000, 17_000_000_000_005];
    for millis in inputs {
      let bytes = rmp_serde::to_vec(&DateTime(millis)).unwrap();
      let actual: DateTime = rmp_serde::from_slice(&bytes).unwrap();
      assert_eq!(actual.millis(), millis);
    }
  }

  #[test]
  fn decodes_bson_dates() {
    #[derive(Deserialize)]
    struct Doc {
      at: DateTime,
    }
    let input = bson::doc! { "at": bson::DateTime::from_millis(1_700_000_000_123) };
    let bytes = bson::to_vec(&input).unwrap();
    let actual: Doc = bson::from_slice(&bytes).unwrap();
    assert_eq!(actual.at.millis(), 1_700_000_000_123);
  }
}
