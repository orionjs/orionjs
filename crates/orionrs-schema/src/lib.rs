//! Orionjs schemas in Rust: clean and validate values exactly like `@orion-js/schema`, which
//! resolvers, echoes and models run on their params before executing.
//!
//! Values are [`Bson`], so they keep what JSON can't: dates, and the int32 / double the Node
//! MongoDB driver stores (an integer that fits in an int32 is an int32, any other number a
//! double). A missing key, or [`Bson::Undefined`], is `undefined`; [`Bson::Null`] is `null`.
//!
//! ```
//! use orionrs_schema::{Field, FieldType, Schema};
//! use serde::Deserialize;
//!
//! #[derive(Deserialize)]
//! struct CreateUser {
//!     name: String,
//!     age: Option<i32>,
//!     tags: Vec<String>,
//! }
//!
//! # async fn run() -> orionrs_core::Result<()> {
//! let params = Schema::new()
//!     .field("name", Field::string().label("Name"))
//!     .field("age", Field::integer().optional().min(0))
//!     .field("tags", Field::array(FieldType::String).default_value(Vec::<String>::new()));
//!
//! // `{name: ' Ana ', age: 30}` is cleaned to `{name: 'Ana', age: 30, tags: []}`.
//! let user: CreateUser = params.parse(serde_json::json!({"name": " Ana ", "age": 30})).await?;
//!
//! // `{age: -1}` fails with `Validation Error: {name: required, age: numberTooSmall}`.
//! let error = params.parse::<CreateUser>(serde_json::json!({"age": -1})).await.err();
//! # Ok(())
//! # }
//! ```

mod clean;
mod date;
mod field;
mod js;
mod schema;
mod types;
mod validate;

#[cfg(test)]
mod tests;

pub use bson::{self, Bson, Document};
use orionrs_core::{Error, Result, ValidationCode};
use serde::de::DeserializeOwned;
use serde_json::Value;

pub use field::Field;
pub use schema::{CustomType, FieldType, Info, Schema};
pub use types::{CleanOptions, ValidateOptions, codes};

impl FieldType {
    /// `clean(type, value)`.
    pub async fn clean(&self, value: impl Into<Bson>) -> Result<Bson> {
        clean::clean(self, value.into(), CleanOptions::default()).await
    }

    /// `clean(type, value, options)`.
    pub async fn clean_with_options(&self, value: impl Into<Bson>, options: CleanOptions) -> Result<Bson> {
        clean::clean(self, value.into(), options).await
    }

    /// `getValidationErrors(type, value)`: the error of each dotted key, in the JS order. Empty
    /// when the value is valid. `Err` only when a custom validator fails.
    pub async fn validation_errors(&self, value: &Bson) -> Result<Vec<(String, ValidationCode)>> {
        validate::validation_errors(self, value, ValidateOptions::default()).await
    }

    /// `validate(type, value)`: an [`Error::Validation`] with the errors and the labels of their
    /// keys.
    pub async fn validate(&self, value: &Bson) -> Result<()> {
        self.validate_with_options(value, ValidateOptions::default()).await
    }

    /// `validate(type, value, options)`.
    pub async fn validate_with_options(&self, value: &Bson, options: ValidateOptions) -> Result<()> {
        let errors = validate::validation_errors(self, value, options).await?;
        if errors.is_empty() {
            return Ok(());
        }
        let mut labels = Vec::new();
        if let Self::Schema(schema) = self {
            schema.labels("", &mut labels);
        }
        Err(Error::validation_with_labels(errors, labels))
    }

    /// `cleanAndValidate(type, value)`: what resolvers do with their params.
    pub async fn clean_and_validate(&self, value: impl Into<Bson>) -> Result<Bson> {
        let cleaned = self.clean(value).await?;
        self.validate(&cleaned).await?;
        Ok(cleaned)
    }

    /// Cleans and validates a JSON value (see [`from_json`]) and deserializes it into `T`. A
    /// value that doesn't deserialize is an [`Error::Internal`]: the schema and `T` disagree.
    pub async fn parse<T: DeserializeOwned>(&self, value: Value) -> Result<T> {
        let cleaned = self.clean_and_validate(from_json(value)).await?;
        bson::from_bson(cleaned).map_err(|error| Error::internal(format!("The cleaned value doesn't match its type: {error}")))
    }
}

/// The same operations, for the schema as the root type (`{type: schema}` in JS).
impl Schema {
    pub async fn clean(&self, value: impl Into<Bson>) -> Result<Bson> {
        self.root().clean(value).await
    }

    pub async fn clean_with_options(&self, value: impl Into<Bson>, options: CleanOptions) -> Result<Bson> {
        self.root().clean_with_options(value, options).await
    }

    pub async fn validation_errors(&self, value: &Bson) -> Result<Vec<(String, ValidationCode)>> {
        self.root().validation_errors(value).await
    }

    pub async fn validate(&self, value: &Bson) -> Result<()> {
        self.root().validate(value).await
    }

    pub async fn validate_with_options(&self, value: &Bson, options: ValidateOptions) -> Result<()> {
        self.root().validate_with_options(value, options).await
    }

    pub async fn clean_and_validate(&self, value: impl Into<Bson>) -> Result<Bson> {
        self.root().clean_and_validate(value).await
    }

    pub async fn parse<T: DeserializeOwned>(&self, value: Value) -> Result<T> {
        self.root().parse(value).await
    }

    fn root(&self) -> FieldType {
        FieldType::Schema(self.clone())
    }
}

/// What a validator returns for a non-string JS value. Mostly an object of errors for the keys
/// under the field: `json_code(json!({"name": "required"}))` on `person` reports
/// `person.name: required`. Numbers and booleans are codes as they are, and falsy values (`0`,
/// `false`, `null`, `""`) are no error, like in JS.
pub fn json_code(value: Value) -> ValidationCode {
    ValidationCode::with_value(js::json_to_string(&value), value)
}

/// A JSON value as JS has it after `JSON.parse`: numbers are JS numbers (stored like the Node
/// driver does), and `{"$date": ...}`-like objects are plain objects.
pub fn from_json(value: Value) -> Bson {
    match value {
        Value::Null => Bson::Null,
        Value::Bool(value) => Bson::Boolean(value),
        Value::Number(number) => js::number(number.as_f64().unwrap_or(f64::NAN)),
        Value::String(value) => Bson::String(value),
        Value::Array(items) => Bson::Array(items.into_iter().map(from_json).collect()),
        Value::Object(object) => js::normalize(Bson::Document(object.into_iter().map(|(key, value)| (key, from_json(value))).collect())),
    }
}

/// A value as `JSON.stringify` sends it: dates as ISO strings, ObjectIds as hex, `NaN` and
/// `Infinity` as `null`, and `undefined` keys left out.
pub fn to_json(value: &Bson) -> Value {
    match value {
        Bson::Null | Bson::Undefined => Value::Null,
        Bson::Boolean(value) => Value::Bool(*value),
        Bson::String(value) => Value::String(value.clone()),
        Bson::Int32(value) => Value::from(*value),
        Bson::Int64(value) => Value::from(*value),
        Bson::Double(value) => js_number_json(*value),
        Bson::DateTime(value) => Value::String(date::to_iso(value.timestamp_millis())),
        Bson::ObjectId(id) => Value::String(id.to_hex()),
        Bson::Array(items) => Value::Array(items.iter().map(to_json).collect()),
        Bson::Document(document) => {
            Value::Object(document.iter().filter(|(_, value)| !matches!(value, Bson::Undefined)).map(|(key, value)| (key.clone(), to_json(value))).collect())
        }
        value => value.clone().into_relaxed_extjson(),
    }
}

/// `1e10` as `10000000000`, not `10000000000.0`, like JS.
#[expect(clippy::cast_possible_truncation, clippy::float_cmp, reason = "a safe integer is exactly an i64")]
fn js_number_json(value: f64) -> Value {
    const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_991.0;
    if value.trunc() == value && value.abs() <= MAX_SAFE_INTEGER {
        return Value::from(value as i64);
    }
    serde_json::Number::from_f64(value).map_or(Value::Null, Value::Number)
}
