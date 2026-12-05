use std::time::Duration;

/// One week, like `DEFAULT_MAX_TRIES_REACHED_RETENTION_MS` in dogs.
pub const DEFAULT_MAX_TRIES_REACHED_RETENTION: Duration = Duration::from_secs(60 * 60 * 24 * 7);

/// The scheduler settings, with the same defaults as `startWorkers` in `@orion-js/dogs`.
/// They apply to the jobs defined in Rust; jobs dispatched to Node use the Node config.
#[derive(Clone, Debug)]
pub struct JobsConfig {
    /// Maximum concurrent executions of Rust jobs. Default 4.
    pub workers_count: usize,
    /// Wait between claims that found nothing. Default 3 seconds.
    pub poll_interval: Duration,
    /// Partitions used to spread claim contention. Must match the Node config. Default 1.
    pub n_partitions: u32,
    /// Lock taken on every claim; a job can override it with `lock_time`. Default 30 seconds.
    pub default_lock_time: Duration,
    /// Tries before an event job is marked `maxTriesReached`. Default unlimited.
    pub max_tries: Option<u32>,
    /// How long `maxTriesReached` event jobs are kept. `None` keeps them. Default one week.
    pub max_tries_reached_retention: Option<Duration>,
}

impl Default for JobsConfig {
    fn default() -> Self {
        Self {
            workers_count: 4,
            poll_interval: Duration::from_secs(3),
            n_partitions: 1,
            default_lock_time: Duration::from_secs(30),
            max_tries: None,
            max_tries_reached_retention: Some(DEFAULT_MAX_TRIES_REACHED_RETENTION),
        }
    }
}

impl JobsConfig {
    /// The delay before a claim that could not start is retried, like
    /// `executionGuardRetryDelayMs` in dogs.
    pub(crate) fn retry_delay(&self) -> Duration {
        self.poll_interval.max(Duration::from_secs(1))
    }
}
