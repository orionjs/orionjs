use crate::codec::{CallInput, RawChunk};
use crate::config::CONFIG;
use crate::registry::{find_export, schema_json, ExportDef};
use crate::NativeError;
use napi::bindgen_prelude::Buffer;
use napi::{Env, JsBuffer, JsObject};
use napi_derive::napi;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::LazyLock;

const STATUS_OK: u8 = 0;
const STATUS_ERROR: u8 = 1;

/// Pool threads run at a lower priority than the JS thread: when the machine is
/// busy, the OS keeps scheduling the event loop instead of Rust work.
fn lower_thread_priority() {
  #[cfg(target_os = "macos")]
  unsafe {
    libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_UTILITY, 0);
  }
  #[cfg(target_os = "linux")]
  unsafe {
    let tid = libc::syscall(libc::SYS_gettid) as libc::id_t;
    libc::setpriority(libc::PRIO_PROCESS, tid, 10);
  }
}

/// Bounded pool (cores - 1 by default) so Rust work never starves the JS thread
/// or libuv (fs, dns, crypto).
static POOL: LazyLock<rayon::ThreadPool> = LazyLock::new(|| {
  rayon::ThreadPoolBuilder::new()
    .num_threads(CONFIG.threads)
    .thread_name(|i| format!("orion-native-{i}"))
    .start_handler(|_| lower_thread_priority())
    .build()
    .expect("failed to build the orion-native thread pool")
});

/// JS sends each raw BSON list as `[data, offsets, data, offsets, ...]`: chunks
/// of concatenated documents, each with a little-endian u32 offset table.
fn raw_input(buffers: Vec<Buffer>) -> napi::Result<Vec<RawChunk>> {
  if buffers.len() % 2 != 0 {
    return Err(napi::Error::from_reason("orion-native: malformed raw BSON argument"));
  }
  let mut chunks = Vec::with_capacity(buffers.len() / 2);
  let mut buffers = buffers.into_iter();
  while let (Some(data), Some(offsets)) = (buffers.next(), buffers.next()) {
    let offsets = offsets
      .chunks_exact(4)
      .map(|chunk| u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]) as usize)
      .collect();
    chunks.push(RawChunk { data, offsets });
  }
  Ok(chunks)
}

fn panic_message(panic: &(dyn std::any::Any + Send)) -> String {
  if let Some(message) = panic.downcast_ref::<&str>() {
    return message.to_string();
  }
  if let Some(message) = panic.downcast_ref::<String>() {
    return message.clone();
  }
  "unknown panic".to_string()
}

/// Runs the export and returns `[status, ...frames]`.
fn run_export(export: &ExportDef, input: CallInput) -> Vec<Vec<u8>> {
  let outcome = catch_unwind(AssertUnwindSafe(|| (export.handler)(input)));
  let result = outcome.unwrap_or_else(|panic| {
    let message = format!("Rust panic in {}: {}", export.name, panic_message(&*panic));
    Err(NativeError::internal(message))
  });
  match result {
    Ok(output) => std::iter::once(vec![STATUS_OK]).chain(output.frames).collect(),
    Err(error) => {
      let envelope = rmp_serde::to_vec_named(&error.to_envelope()).unwrap_or_default();
      vec![vec![STATUS_ERROR], envelope]
    }
  }
}

#[napi(js_name = "__orionCall")]
pub fn orion_call(
  env: Env,
  name: String,
  packed: JsBuffer,
  framed: Vec<Vec<Buffer>>,
  raw: Vec<Vec<Buffer>>,
  bytes: Vec<JsBuffer>,
) -> napi::Result<JsObject> {
  let export = find_export(&name).ok_or_else(|| {
    napi::Error::from_reason(format!("orion-native: unknown export \"{name}\", rebuild the bindings"))
  })?;
  let input = CallInput {
    packed: packed.into_value()?.to_vec(),
    // Frames and raw data are created by the JS runtime, so they are read in place.
    // Caller-owned values (packed args reuse packr's buffer, Bytes) are copied.
    framed: framed.into_iter().map(Some).collect(),
    raw: raw.into_iter().map(|list| raw_input(list).map(Some)).collect::<napi::Result<_>>()?,
    bytes: bytes.into_iter().map(|b| Ok(Some(b.into_value()?.to_vec()))).collect::<napi::Result<_>>()?,
  };

  let (deferred, promise) = env.create_deferred::<Vec<Buffer>, _>()?;
  POOL.spawn(move || {
    let frames = run_export(export, input);
    deferred.resolve(move |_env| Ok(frames.into_iter().map(Buffer::from).collect()));
  });
  Ok(promise)
}

#[napi(js_name = "__orionSchema")]
pub fn orion_schema() -> String {
  schema_json()
}
