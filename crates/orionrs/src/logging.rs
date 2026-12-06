//! Logs in the format of `@orion-js/logger`.
//!
//! In production (`NODE_ENV=production` without `ORION_DEV`), each event is one JSON line with
//! the fields of the JS logger's JSON format, so queries over the logs of a Node service keep
//! working when it moves to Rust:
//!
//! ```json
//! {"level":"info","message":"Link created","fileName":"url_shortener::links","metadata":{"value":{"identifier":"abc"}},"timestamp":"2026-01-01T00:00:00.000Z"}
//! ```
//!
//! `fileName` is the event's target (its module path) and `metadata.value` has its fields.
//! Elsewhere logs are readable text. `RUST_LOG` filters both (default `info`).

use std::fmt::Write as _;
use std::io::Write as _;

use serde_json::{Map, Value};
use tracing::field::{Field, Visit};
use tracing::{Event, Level, Subscriber};
use tracing_subscriber::layer::{Context, Layer, SubscriberExt as _};
use tracing_subscriber::util::SubscriberInitExt as _;
use tracing_subscriber::{EnvFilter, Registry};

/// Installs the logger, unless the process already has one. [`crate::App::run`] calls it;
/// call it first in `main` to also keep what is logged before `run`.
pub fn init() {
    install(None);
}

/// [`init`] with another layer that gets the events too, like `sentry_tracing::layer()` to
/// send errors to Sentry, as `logger.error` does in Orionjs apps with Sentry. Call it first in
/// `main`; [`crate::App::run`] keeps it.
pub fn init_with<L: Layer<Registry> + Send + Sync + 'static>(layer: L) {
    install(Some(Box::new(layer)));
}

fn install(layer: Option<Box<dyn Layer<Registry> + Send + Sync>>) {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    let registry = tracing_subscriber::registry().with(layer).with(filter);
    let _ = if is_json() {
        registry.with(OrionJsonLayer).try_init()
    } else {
        registry.with(tracing_subscriber::fmt::layer()).try_init()
    };
}

/// The JS logger's rule: JSON when `NODE_ENV` is `production` and `ORION_DEV` is empty.
fn is_json() -> bool {
    std::env::var("NODE_ENV").is_ok_and(|env| env == "production")
        && std::env::var_os("ORION_DEV").is_none_or(|dev| dev.is_empty())
}

/// The JSON format of `@orion-js/logger` as a `tracing` layer.
#[derive(Debug, Clone, Copy, Default)]
struct OrionJsonLayer;

impl<S: Subscriber> Layer<S> for OrionJsonLayer {
    fn on_event(&self, event: &Event<'_>, _context: Context<'_, S>) {
        let now = orionrs_mongo::date::to_iso_string(orionrs_mongo::bson::DateTime::now()).unwrap_or_default();
        let line = format_event(event, &now);
        let _ = writeln!(std::io::stdout().lock(), "{line}");
    }
}

/// The JSON line of an event, in the key order of the JS logger.
fn format_event(event: &Event<'_>, timestamp: &str) -> String {
    let mut fields = Fields::default();
    event.record(&mut fields);
    let message = fields.0.shift_remove("message").unwrap_or_else(|| Value::String(String::new()));
    let mut metadata = Map::new();
    if !fields.0.is_empty() {
        metadata.insert("value".into(), Value::Object(fields.0));
    }
    let entries = [
        ("level", Value::from(level_name(*event.metadata().level()))),
        ("message", message),
        ("fileName", Value::from(event.metadata().target())),
        ("metadata", Value::Object(metadata)),
        ("timestamp", Value::from(timestamp)),
    ];
    let mut line = String::from("{");
    for (index, (key, value)) in entries.iter().enumerate() {
        if index > 0 {
            line.push(',');
        }
        let _ = write!(line, "\"{key}\":{value}");
    }
    line.push('}');
    line
}

/// The npm level names winston uses.
fn level_name(level: Level) -> &'static str {
    match level {
        Level::ERROR => "error",
        Level::WARN => "warn",
        Level::INFO => "info",
        Level::DEBUG => "debug",
        Level::TRACE => "silly",
    }
}

#[derive(Default)]
struct Fields(Map<String, Value>);

impl Visit for Fields {
    fn record_str(&mut self, field: &Field, value: &str) {
        self.0.insert(field.name().into(), value.into());
    }

    fn record_i64(&mut self, field: &Field, value: i64) {
        self.0.insert(field.name().into(), value.into());
    }

    fn record_u64(&mut self, field: &Field, value: u64) {
        self.0.insert(field.name().into(), value.into());
    }

    fn record_f64(&mut self, field: &Field, value: f64) {
        self.0.insert(field.name().into(), value.into());
    }

    fn record_bool(&mut self, field: &Field, value: bool) {
        self.0.insert(field.name().into(), value.into());
    }

    fn record_error(&mut self, field: &Field, value: &(dyn std::error::Error + 'static)) {
        self.0.insert(field.name().into(), value.to_string().into());
    }

    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        self.0.insert(field.name().into(), format!("{value:?}").into());
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use tracing::Subscriber;
    use tracing_subscriber::layer::{Context, Layer, SubscriberExt as _};

    use super::format_event;

    /// Collects the formatted lines with a fixed timestamp.
    struct Capture(Arc<Mutex<Vec<String>>>);

    impl<S: Subscriber> Layer<S> for Capture {
        fn on_event(&self, event: &tracing::Event<'_>, _context: Context<'_, S>) {
            self.0.lock().unwrap().push(format_event(event, "2026-01-01T00:00:00.000Z"));
        }
    }

    #[test]
    fn formats_events_like_the_orionjs_logger() {
        let lines = Arc::new(Mutex::new(Vec::new()));
        let subscriber = tracing_subscriber::registry().with(Capture(lines.clone()));
        tracing::subscriber::with_default(subscriber, || {
            tracing::info!(target: "links", identifier = "abc", views = 3, "Link created");
            tracing::warn!("No fields");
        });
        let lines = lines.lock().unwrap();
        assert_eq!(
            lines[0],
            r#"{"level":"info","message":"Link created","fileName":"links","metadata":{"value":{"identifier":"abc","views":3}},"timestamp":"2026-01-01T00:00:00.000Z"}"#
        );
        assert_eq!(
            lines[1],
            r#"{"level":"warn","message":"No fields","fileName":"orionrs::logging::tests","metadata":{},"timestamp":"2026-01-01T00:00:00.000Z"}"#
        );
    }
}
