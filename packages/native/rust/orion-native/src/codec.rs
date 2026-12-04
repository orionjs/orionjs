use crate::config::CONFIG;
use crate::{Bytes, NativeError, RawBsonList, Result};
use rayon::prelude::*;
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_path_to_error::{Path, Segment};

/// A buffer created by the JS runtime itself (never by user code), read
/// off-thread without copying. napi keeps it alive until it is dropped.
pub(crate) type SharedBuffer = napi::bindgen_prelude::Buffer;

/// Raw BSON documents, concatenated by the JS runtime into chunks.
pub(crate) struct RawChunk {
  pub data: SharedBuffer,
  /// `offsets[i]..offsets[i + 1]` is document `i` of this chunk.
  pub offsets: Vec<usize>,
}

/// The arguments of one call, already copied out of JS memory.
pub struct CallInput {
  pub(crate) packed: Vec<u8>,
  pub(crate) framed: Vec<Option<Vec<SharedBuffer>>>,
  pub(crate) raw: Vec<Option<Vec<RawChunk>>>,
  pub(crate) bytes: Vec<Option<Vec<u8>>>,
}

fn format_path(prefix: &str, path: &Path) -> String {
  let mut key = prefix.to_string();
  for segment in path.iter() {
    let part = match segment {
      Segment::Seq { index } => index.to_string(),
      Segment::Map { key } => key.clone(),
      Segment::Enum { variant } => variant.clone(),
      Segment::Unknown => continue,
    };
    if !key.is_empty() {
      key.push('.');
    }
    key.push_str(&part);
  }
  key
}

fn decode_error<E: std::fmt::Display>(prefix: &str, error: serde_path_to_error::Error<E>) -> NativeError {
  let key = format_path(prefix, error.path());
  let key = if key.is_empty() { "value".to_string() } else { key };
  NativeError::validation([(key, error.inner().to_string())])
}

/// Packed params arrive as an array; name the first path segment after the param.
fn packed_prefix_error<E: std::fmt::Display>(
  names: &[&str],
  error: serde_path_to_error::Error<E>,
) -> NativeError {
  let mut segments = error.path().iter();
  let first = match segments.next() {
    Some(Segment::Seq { index }) => names.get(*index).copied().unwrap_or("args").to_string(),
    _ => "args".to_string(),
  };
  let mut key = first;
  for segment in segments {
    match segment {
      Segment::Seq { index } => key.push_str(&format!(".{index}")),
      Segment::Map { key: part } | Segment::Enum { variant: part } => key.push_str(&format!(".{part}")),
      Segment::Unknown => {}
    }
  }
  NativeError::validation([(key, error.inner().to_string())])
}

impl CallInput {
  pub fn decode_packed<T: DeserializeOwned>(&self, names: &[&str]) -> Result<T> {
    let mut deserializer = rmp_serde::Deserializer::new(&self.packed[..]);
    serde_path_to_error::deserialize(&mut deserializer).map_err(|e| packed_prefix_error(names, e))
  }

  /// A frame is a concatenation of MessagePack values.
  pub fn take_framed<T: DeserializeOwned>(&mut self, index: usize, name: &str) -> Result<Vec<T>> {
    let frames = self.framed.get_mut(index).and_then(Option::take).unwrap_or_default();
    let mut items = Vec::new();
    for frame in &frames {
      let mut rest: &[u8] = frame.as_ref();
      while !rest.is_empty() {
        let mut deserializer = rmp_serde::Deserializer::new(&mut rest);
        let prefix = format!("{name}.{}", items.len());
        let item =
          serde_path_to_error::deserialize(&mut deserializer).map_err(|e| decode_error(&prefix, e))?;
        items.push(item);
      }
    }
    Ok(items)
  }

  pub fn take_raw<T: DeserializeOwned + Send>(&mut self, index: usize, name: &str) -> Result<RawBsonList<T>> {
    let chunks = self.raw.get_mut(index).and_then(Option::take).unwrap_or_default();
    let docs: Vec<&[u8]> = chunks
      .iter()
      .flat_map(|chunk| {
        let data: &[u8] = chunk.data.as_ref();
        chunk.offsets.windows(2).map(move |range| &data[range[0]..range[1]])
      })
      .collect();
    let items = docs
      .par_iter()
      .enumerate()
      .map(|(i, doc)| {
        bson::from_slice::<T>(doc).map_err(|e| NativeError::validation([(format!("{name}.{i}"), e.to_string())]))
      })
      .collect::<Result<Vec<T>>>()?;
    Ok(RawBsonList(items))
  }

  pub fn take_bytes(&mut self, index: usize) -> Bytes {
    Bytes(self.bytes.get_mut(index).and_then(Option::take).unwrap_or_default())
  }
}

/// The encoded result of one call: zero or more frames.
pub struct CallOutput {
  pub(crate) frames: Vec<Vec<u8>>,
}

fn check_size(total: usize) -> Result<()> {
  if total <= CONFIG.max_bytes {
    return Ok(());
  }
  Err(NativeError::payload_too_large(format!(
    "native result is larger than ORION_NATIVE_MAX_BYTES ({} bytes)",
    CONFIG.max_bytes
  )))
}

impl CallOutput {
  pub fn void() -> Result<Self> {
    Ok(Self { frames: Vec::new() })
  }

  pub fn single<T: Serialize>(value: &T) -> Result<Self> {
    let bytes = rmp_serde::to_vec_named(value)?;
    check_size(bytes.len())?;
    Ok(Self { frames: vec![bytes] })
  }

  /// Items are encoded one by one and grouped into frames of at most
  /// `frame_items` items, closing a frame once it reaches `frame_bytes`.
  pub fn framed<T: Serialize>(items: &[T]) -> Result<Self> {
    let mut frames = Vec::new();
    let mut frame = Vec::new();
    let mut count = 0;
    let mut total = 0;
    for item in items {
      let before = frame.len();
      rmp_serde::encode::write_named(&mut frame, item)?;
      total += frame.len() - before;
      check_size(total)?;
      count += 1;
      if frame.len() >= CONFIG.frame_bytes || count >= CONFIG.frame_items {
        frames.push(std::mem::take(&mut frame));
        count = 0;
      }
    }
    if !frame.is_empty() {
      frames.push(frame);
    }
    Ok(Self { frames })
  }

  pub fn bytes(value: Bytes) -> Result<Self> {
    check_size(value.0.len())?;
    Ok(Self { frames: vec![value.0] })
  }
}
