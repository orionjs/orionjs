//! Connection and subscription options, with the same defaults and validation as JS Pulse.

use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use mongodb::Database;
use serde::{Deserialize, Serialize};

use crate::documents::{int_to_js, now_ms};
use crate::error::{PulseError, Result, configuration};

const WEEK: Duration = Duration::from_secs(7 * 24 * 60 * 60);
const MAX_DATE_MS: f64 = 8_640_000_000_000_000.0;

pub type ErrorHandler = Arc<dyn Fn(&PulseError) + Send + Sync>;

pub(crate) enum Source {
    Database(Database),
    Url {
        url: String,
        database_name: Option<String>,
        max_pool_size: u32,
        max_idle_time: Duration,
        tls_ca_file: Option<PathBuf>,
    },
}

/// How to connect. Replicas of the same service share a `consumer_group`.
pub struct ConnectOptions {
    pub(crate) source: Source,
    pub(crate) consumer_group: String,
    pub(crate) collection_prefix: String,
    pub(crate) event_retention: Option<Duration>,
    pub(crate) history_retention: Option<Duration>,
    pub(crate) poll_interval: Duration,
    pub(crate) worker_count: usize,
    pub(crate) lock_timeout: Duration,
    pub(crate) discovery_lock_timeout: Duration,
    pub(crate) on_error: Option<ErrorHandler>,
}

/// Leaves out the connection source: its url may have credentials.
impl std::fmt::Debug for ConnectOptions {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ConnectOptions")
            .field("consumer_group", &self.consumer_group)
            .field("collection_prefix", &self.collection_prefix)
            .finish_non_exhaustive()
    }
}

impl ConnectOptions {
    /// Uses an existing database (and its client's connection pool).
    pub fn new(database: Database, consumer_group: impl Into<String>) -> Self {
        Self::with_source(Source::Database(database), consumer_group.into())
    }

    /// Opens its own client, like JS Pulse: at most one pooled connection by default.
    /// The database comes from the URL unless [`ConnectOptions::database_name`] is set. A
    /// TLS URL without `tlsCAFile` trusts the CA file in `MONGO_TLS_CA_FILE`, like
    /// `orionrs_mongo::client_options` (see [`ConnectOptions::tls_ca_file`]).
    pub fn from_url(url: impl Into<String>, consumer_group: impl Into<String>) -> Self {
        let source = Source::Url {
            url: url.into(),
            database_name: None,
            max_pool_size: 1,
            max_idle_time: Duration::from_secs(30),
            tls_ca_file: std::env::var("MONGO_TLS_CA_FILE").ok().filter(|path| !path.is_empty()).map(PathBuf::from),
        };
        Self::with_source(source, consumer_group.into())
    }

    fn with_source(source: Source, consumer_group: String) -> Self {
        Self {
            source,
            consumer_group,
            collection_prefix: "orionjs.pulse".to_string(),
            event_retention: Some(WEEK),
            history_retention: Some(WEEK),
            poll_interval: Duration::from_millis(3000),
            worker_count: 4,
            lock_timeout: Duration::from_millis(30_000),
            discovery_lock_timeout: Duration::from_millis(10_000),
            on_error: None,
        }
    }

    /// Only for [`ConnectOptions::from_url`].
    pub fn database_name(mut self, name: impl Into<String>) -> Self {
        if let Source::Url { database_name, .. } = &mut self.source {
            *database_name = Some(name.into());
        }
        self
    }

    /// Only for [`ConnectOptions::from_url`]. Defaults to 1.
    pub fn max_pool_size(mut self, size: u32) -> Self {
        if let Source::Url { max_pool_size, .. } = &mut self.source {
            *max_pool_size = size;
        }
        self
    }

    /// Only for [`ConnectOptions::from_url`]. Defaults to 30 seconds.
    /// The CA file a TLS URL without `tlsCAFile` trusts, for a cluster with a private CA (what
    /// `NODE_EXTRA_CA_CERTS` does in Node). Defaults to `MONGO_TLS_CA_FILE` from the process.
    /// Only for [`ConnectOptions::from_url`]. With the CA in the Orionjs env file
    /// (`env.get("mongo_tls_ca_file", "MONGO_TLS_CA_FILE")`, an `Option`):
    ///
    /// ```no_run
    /// # fn run(url: &str, ca_file_in_env: Option<String>) {
    /// use orionrs_pulse::ConnectOptions;
    ///
    /// let mut options = ConnectOptions::from_url(url, "my-service");
    /// if let Some(ca_file) = ca_file_in_env {
    ///     options = options.tls_ca_file(ca_file);
    /// }
    /// # let _ = options;
    /// # }
    /// ```
    pub fn tls_ca_file(mut self, path: impl Into<PathBuf>) -> Self {
        if let Source::Url { tls_ca_file, .. } = &mut self.source {
            *tls_ca_file = Some(path.into());
        }
        self
    }

    pub fn max_idle_time(mut self, time: Duration) -> Self {
        if let Source::Url { max_idle_time, .. } = &mut self.source {
            *max_idle_time = time;
        }
        self
    }

    /// Defaults to `orionjs.pulse`.
    pub fn collection_prefix(mut self, prefix: impl Into<String>) -> Self {
        self.collection_prefix = prefix.into();
        self
    }

    /// How long events are kept. `None` keeps them forever. Defaults to a week.
    pub fn event_retention(mut self, retention: Option<Duration>) -> Self {
        self.event_retention = retention;
        self
    }

    /// How long finished deliveries are kept. `None` keeps them forever. Defaults to a week.
    pub fn history_retention(mut self, retention: Option<Duration>) -> Self {
        self.history_retention = retention;
        self
    }

    /// Defaults to 3 seconds.
    pub fn poll_interval(mut self, interval: Duration) -> Self {
        self.poll_interval = interval;
        self
    }

    /// Handler executions running at the same time in this process. Defaults to 4.
    pub fn worker_count(mut self, count: usize) -> Self {
        self.worker_count = count;
        self
    }

    /// Handler lock, renewed every third of it while the handler runs. Defaults to 30 seconds.
    pub fn lock_timeout(mut self, timeout: Duration) -> Self {
        self.lock_timeout = timeout;
        self
    }

    /// Discovery leader lease per topic. Defaults to 10 seconds.
    pub fn discovery_lock_timeout(mut self, timeout: Duration) -> Self {
        self.discovery_lock_timeout = timeout;
        self
    }

    /// Receives Pulse's own errors. Defaults to logging them with `tracing`.
    pub fn on_error(mut self, handler: impl Fn(&PulseError) + Send + Sync + 'static) -> Self {
        self.on_error = Some(Arc::new(handler));
        self
    }
}

#[derive(Clone)]
pub(crate) struct ResolvedConnectOptions {
    pub consumer_group: String,
    pub collection_prefix: String,
    pub event_retention_ms: Option<i64>,
    pub history_retention_ms: Option<i64>,
    pub poll_interval_ms: i64,
    pub worker_count: usize,
    pub lock_timeout_ms: i64,
    pub discovery_lock_timeout_ms: i64,
    pub on_error: ErrorHandler,
}

fn millis(duration: Duration) -> i64 {
    i64::try_from(duration.as_millis()).unwrap_or(i64::MAX)
}

fn assert_non_empty(value: &str, name: &str) -> Result<()> {
    if value.trim().is_empty() {
        return Err(configuration(format!("{name} must be a non-empty string.")));
    }
    Ok(())
}

fn assert_positive(value: i64, name: &str) -> Result<()> {
    if value <= 0 {
        return Err(configuration(format!("{name} must be a positive number.")));
    }
    Ok(())
}

impl ConnectOptions {
    pub(crate) fn resolve(&self) -> Result<ResolvedConnectOptions> {
        assert_non_empty(&self.consumer_group, "consumerGroup")?;
        assert_non_empty(&self.collection_prefix, "collectionPrefix")?;
        let resolved = ResolvedConnectOptions {
            consumer_group: self.consumer_group.clone(),
            collection_prefix: self.collection_prefix.clone(),
            event_retention_ms: self.event_retention.map(millis),
            history_retention_ms: self.history_retention.map(millis),
            poll_interval_ms: millis(self.poll_interval),
            worker_count: self.worker_count,
            lock_timeout_ms: millis(self.lock_timeout),
            discovery_lock_timeout_ms: millis(self.discovery_lock_timeout),
            on_error: self.on_error.clone().unwrap_or_else(|| {
                Arc::new(|error: &PulseError| tracing::error!(%error, name = error.name(), "[Pulse]"))
            }),
        };
        assert_positive(resolved.poll_interval_ms, "pollIntervalMs")?;
        if resolved.worker_count == 0 {
            return Err(configuration("workerCount must be a positive integer."));
        }
        if let Source::Url { max_pool_size: 0, .. } = self.source {
            return Err(configuration("maxPoolSize must be a positive integer."));
        }
        assert_positive(resolved.lock_timeout_ms, "lockTimeoutMs")?;
        assert_positive(resolved.discovery_lock_timeout_ms, "discoveryLockTimeoutMs")?;
        Ok(resolved)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OffsetReset {
    Latest,
    Earliest,
}

impl OffsetReset {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Latest => "latest",
            Self::Earliest => "earliest",
        }
    }

    pub(crate) fn parse(value: &str) -> Option<Self> {
        match value {
            "latest" => Some(Self::Latest),
            "earliest" => Some(Self::Earliest),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DeliveryMode {
    #[serde(rename = "at-least-once")]
    AtLeastOnce,
    #[serde(rename = "at-most-once")]
    AtMostOnce,
}

impl DeliveryMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::AtLeastOnce => "at-least-once",
            Self::AtMostOnce => "at-most-once",
        }
    }

    pub(crate) fn parse(value: &str) -> Option<Self> {
        match value {
            "at-least-once" => Some(Self::AtLeastOnce),
            "at-most-once" => Some(Self::AtMostOnce),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReceiverMode {
    Single,
    Batch,
}

impl ReceiverMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Single => "single",
            Self::Batch => "batch",
        }
    }

    pub(crate) fn parse(value: &str) -> Option<Self> {
        match value {
            "single" => Some(Self::Single),
            "batch" => Some(Self::Batch),
            _ => None,
        }
    }
}

impl fmt::Display for ReceiverMode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// Subscription settings, the same as JS `PulseSubscribeOptions` (and deserializable from
/// its camelCase JSON). Unset values use the JS defaults.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubscribeOptions {
    /// Version of the persisted settings. Higher versions win. Defaults to 0.
    pub config_version: Option<i64>,
    /// Where a new subscription starts. Defaults to `latest`.
    pub offset_reset: Option<OffsetReset>,
    /// Defaults to at-least-once.
    pub delivery: Option<DeliveryMode>,
    /// Defaults to 3.
    pub max_retries: Option<i64>,
    /// Defaults to 1000.
    pub retry_delay_ms: Option<f64>,
    /// Defaults to 2.
    pub retry_backoff_multiplier: Option<f64>,
    /// Defaults to the worker count. Not persisted.
    pub max_concurrency: Option<usize>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ResolvedSubscribeOptions {
    pub config_version: i64,
    pub offset_reset: OffsetReset,
    pub delivery: DeliveryMode,
    pub max_retries: i64,
    pub retry_delay_ms: f64,
    pub retry_backoff_multiplier: f64,
    pub max_concurrency: usize,
    pub receiver_mode: ReceiverMode,
    pub batch_size: i64,
}

impl SubscribeOptions {
    pub(crate) fn resolve(
        &self,
        worker_count: usize,
        receiver_mode: ReceiverMode,
        batch_size: i64,
    ) -> Result<ResolvedSubscribeOptions> {
        let mut resolved = ResolvedSubscribeOptions {
            config_version: self.config_version.unwrap_or(0),
            offset_reset: self.offset_reset.unwrap_or(OffsetReset::Latest),
            delivery: self.delivery.unwrap_or(DeliveryMode::AtLeastOnce),
            max_retries: self.max_retries.unwrap_or(3),
            retry_delay_ms: self.retry_delay_ms.unwrap_or(1000.0),
            retry_backoff_multiplier: self.retry_backoff_multiplier.unwrap_or(2.0),
            max_concurrency: self.max_concurrency.unwrap_or(worker_count),
            receiver_mode,
            batch_size,
        };
        if resolved.config_version < 0 {
            return Err(configuration("configVersion must be zero or a positive integer."));
        }
        if resolved.max_retries < 0 {
            return Err(configuration("maxRetries must be zero or a positive integer."));
        }
        if !resolved.retry_delay_ms.is_finite() || resolved.retry_delay_ms < 0.0 {
            return Err(configuration("retryDelayMs must be zero or a positive number."));
        }
        if !resolved.retry_backoff_multiplier.is_finite() || resolved.retry_backoff_multiplier <= 0.0 {
            return Err(configuration("retryBackoffMultiplier must be a positive number."));
        }
        if resolved.max_concurrency == 0 {
            return Err(configuration("maxConcurrency must be a positive integer."));
        }
        if resolved.batch_size <= 0 {
            return Err(configuration("batchSize must be a positive integer."));
        }
        if resolved.delivery == DeliveryMode::AtMostOnce {
            if self.max_retries.is_some_and(|retries| retries > 0) {
                return Err(configuration(
                    "maxRetries must be zero or omitted when delivery is \"at-most-once\".",
                ));
            }
            resolved.max_retries = 0;
        }
        assert_retry_schedule(&resolved)?;
        Ok(resolved)
    }
}

fn assert_retry_schedule(options: &ResolvedSubscribeOptions) -> Result<()> {
    if options.max_retries == 0 || options.retry_delay_ms == 0.0 {
        return Ok(());
    }
    let largest_multiplier = if options.retry_backoff_multiplier <= 1.0 {
        1.0
    } else {
        let exponent = int_to_js((options.max_retries - 1).max(0));
        options.retry_backoff_multiplier.powf(exponent)
    };
    let largest_delay = options.retry_delay_ms * largest_multiplier;
    if !largest_delay.is_finite() || largest_delay > MAX_DATE_MS - int_to_js(now_ms()) {
        return Err(configuration("retry settings produce a nextAttemptAt outside MongoDB Date range."));
    }
    Ok(())
}
