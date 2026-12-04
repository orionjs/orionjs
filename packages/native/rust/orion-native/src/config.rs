use std::sync::LazyLock;

/// Limits shared with the JS side. Both read the same env vars.
pub(crate) struct Config {
  pub threads: usize,
  pub frame_bytes: usize,
  pub frame_items: usize,
  pub max_bytes: usize,
}

fn env_usize(name: &str, default: usize) -> usize {
  std::env::var(name).ok().and_then(|value| value.parse().ok()).unwrap_or(default)
}

fn default_threads() -> usize {
  let cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2);
  cores.saturating_sub(1).max(1)
}

pub(crate) static CONFIG: LazyLock<Config> = LazyLock::new(|| Config {
  threads: env_usize("ORION_NATIVE_THREADS", default_threads()),
  frame_bytes: env_usize("ORION_NATIVE_FRAME_BYTES", 512 * 1024),
  frame_items: 512,
  max_bytes: env_usize("ORION_NATIVE_MAX_BYTES", 64 * 1024 * 1024),
});
