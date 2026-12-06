//! The `Date` scalar of `@orion-js/graphql`.

use async_graphql::{InputValueError, InputValueResult, Scalar, ScalarType, Value};
use orionrs_mongo::bson::DateTime;

/// The `Date` scalar of Orionjs schemas: an ISO 8601 string (`2026-01-01T00:00:00.000Z`) in
/// GraphQL and a BSON date in MongoDB.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Date(pub DateTime);

impl From<DateTime> for Date {
    fn from(date: DateTime) -> Self {
        Self(date)
    }
}

impl From<Date> for DateTime {
    fn from(date: Date) -> Self {
        date.0
    }
}

/// Reads RFC 3339 strings, with the errors of `graphql-scalars`' `DateTime`, which Orionjs uses.
#[Scalar(name = "Date")]
impl ScalarType for Date {
    fn parse(value: Value) -> InputValueResult<Self> {
        match value {
            Value::String(text) => parse(&text).map(Self).ok_or_else(|| {
                InputValueError::custom(format!("DateTime cannot represent an invalid date-time-string {text}."))
            }),
            other => Err(InputValueError::custom(format!("DateTime cannot represent non string or Date type {other}"))),
        }
    }

    fn to_value(&self) -> Value {
        Value::String(orionrs_mongo::date::to_iso_string(self.0).unwrap_or_default())
    }
}

/// Milliseconds rounded down, like `Date` in JS (also before 1970).
fn parse(text: &str) -> Option<DateTime> {
    let date = time::OffsetDateTime::parse(text, &time::format_description::well_known::Rfc3339).ok()?;
    let millis = date.unix_timestamp_nanos().div_euclid(1_000_000);
    Some(DateTime::from_millis(i64::try_from(millis).ok()?))
}
