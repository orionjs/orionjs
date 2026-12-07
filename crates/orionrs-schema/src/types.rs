//! The clean and the validation of each field type, like `fieldTypes` in `@orion-js/schema`.

use std::sync::LazyLock;

use bson::Bson;
use orionrs_core::{Error, Result, ValidationCode};
use regex::Regex;

use crate::field::Field;
use crate::schema::{FieldType, Info};
use crate::{date, js};

/// The options of `clean`, with the JS defaults.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[expect(clippy::struct_excessive_bools, reason = "the options of the JS clean")]
pub struct CleanOptions {
    /// Converts values to the field's type: `'12'` to `12` for a number. Default `true`.
    pub auto_convert: bool,
    /// Removes the keys that aren't in the schema. Default `true`.
    pub filter: bool,
    /// Trims strings, IDs and enums. Default `true`.
    pub trim_strings: bool,
    /// Removes the keys of empty strings. Default `false`.
    pub remove_empty_strings: bool,
}

impl Default for CleanOptions {
    fn default() -> Self {
        Self { auto_convert: true, filter: true, trim_strings: true, remove_empty_strings: false }
    }
}

/// The options of `validate`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ValidateOptions {
    /// Doesn't report missing required fields, like a JS `$set` validation. Default `false`.
    pub omit_required: bool,
}

/// The error codes of `@orion-js/schema` (`Errors`).
pub mod codes {
    pub const NOT_IN_SCHEMA: &str = "notInSchema";
    pub const REQUIRED: &str = "required";
    pub const NOT_AN_ARRAY: &str = "notAnArray";
    pub const NOT_AN_OBJECT: &str = "notAnObject";
    pub const NOT_A_STRING: &str = "notAString";
    pub const NOT_A_DATE: &str = "notADate";
    pub const NOT_AN_INTEGER: &str = "notAnInteger";
    pub const NOT_A_NUMBER: &str = "notANumber";
    pub const NOT_AN_ID: &str = "notAnId";
    pub const STRING_TOO_SHORT: &str = "stringTooShort";
    pub const STRING_TOO_LONG: &str = "stringTooLong";
    pub const NUMBER_TOO_SMALL: &str = "numberTooSmall";
    pub const NUMBER_TOO_BIG: &str = "numberTooBig";
    pub const NOT_A_BOOLEAN: &str = "notABoolean";
    pub const NOT_AN_EMAIL: &str = "notAnEmail";
    pub const NOT_UNIQUE: &str = "notUnique";
    pub const NOT_AN_ALLOWED_VALUE: &str = "notAnAllowedValue";
}

/// The type's own clean, for values that aren't `null` or `undefined`. `None` is `undefined`.
pub(crate) async fn clean(field_type: &FieldType, value: Bson, options: CleanOptions, info: impl FnOnce() -> Info) -> Result<Option<Bson>> {
    let value = match field_type {
        FieldType::String | FieldType::Enum(_) => return clean_string(value, options),
        FieldType::Id if matches!(value, Bson::String(_)) || js::is_integer(&value) => return clean_string(value, CleanOptions { auto_convert: true, ..options }),
        FieldType::Number => match value {
            Bson::String(string) if options.auto_convert => js::number(js::string_to_number(&string)),
            value => value,
        },
        FieldType::Boolean if options.auto_convert => clean_boolean(value),
        FieldType::Date if options.auto_convert => clean_date(value),
        FieldType::Email => match value {
            Bson::String(string) => Bson::String(string.to_lowercase()),
            value => value,
        },
        FieldType::Array(_) if options.auto_convert && !matches!(value, Bson::Array(_)) => Bson::Array(vec![value]),
        FieldType::Schema(schema) => match value {
            Bson::Document(document) if options.filter => Bson::Document(document.into_iter().filter(|(key, _)| schema.has_key(key)).collect()),
            value => value,
        },
        FieldType::Custom(custom) => match &custom.clean {
            Some(clean) => return clean(Some(value), info()).await,
            None => value,
        },
        _ => value,
    };
    Ok(Some(value))
}

/// `String(value)`, `trim()` and `removeEmptyStrings`. Like JS, trimming something that isn't a
/// string (without `autoConvert`) fails.
fn clean_string(value: Bson, options: CleanOptions) -> Result<Option<Bson>> {
    let mut value = if options.auto_convert { Bson::String(js::to_string(&value)) } else { value };
    if options.trim_strings {
        let Bson::String(string) = &value else {
            return Err(Error::internal("value.trim is not a function"));
        };
        value = Bson::String(js::trim(string).to_owned());
    }
    if options.remove_empty_strings && value.as_str() == Some("") {
        return Ok(None);
    }
    Ok(Some(value))
}

fn clean_boolean(value: Bson) -> Bson {
    match value {
        Bson::String(string) if string == "true" => Bson::Boolean(true),
        Bson::String(string) if string == "false" => Bson::Boolean(false),
        value => js::as_number(&value).map_or(value, |number| Bson::Boolean(number != 0.0)),
    }
}

fn clean_date(value: Bson) -> Bson {
    let date = match &value {
        Bson::String(string) => date::parse(string),
        value => js::as_number(value).and_then(date::from_number),
    };
    date.map_or(value, Bson::DateTime)
}

/// The type's own validation of a value that isn't `null` or `undefined`.
pub(crate) async fn validate(field_type: &FieldType, field: Option<&Field>, value: &Bson, info: impl FnOnce() -> Info) -> Result<Option<ValidationCode>> {
    let optional = field.is_some_and(|field| field.optional);
    let code = match field_type {
        FieldType::String => validate_string(field, value),
        FieldType::Integer if !js::is_integer(value) => Some(codes::NOT_AN_INTEGER),
        FieldType::Number | FieldType::Integer => validate_number(field, value),
        FieldType::Boolean => (!matches!(value, Bson::Boolean(_))).then_some(codes::NOT_A_BOOLEAN),
        FieldType::Date => (!matches!(value, Bson::DateTime(_))).then_some(codes::NOT_A_DATE),
        FieldType::Id => (!matches!(value, Bson::String(_)) && !js::is_integer(value)).then_some(codes::NOT_AN_ID),
        FieldType::Email => validate_email(optional, value),
        FieldType::Blackbox | FieldType::Schema(_) => (!matches!(value, Bson::Document(_))).then_some(codes::NOT_AN_OBJECT),
        FieldType::Any => None,
        FieldType::Enum(values) => match value {
            Bson::String(string) if !values.contains(string) => Some(codes::NOT_AN_ALLOWED_VALUE),
            Bson::String(string) if string.is_empty() && !optional => Some(codes::REQUIRED),
            Bson::String(_) => None,
            _ => Some(codes::NOT_A_STRING),
        },
        FieldType::Array(_) => (!matches!(value, Bson::Array(_))).then_some(codes::NOT_AN_ARRAY),
        FieldType::Custom(custom) => {
            return match &custom.validate {
                Some(validate) => validate(Some(value.clone()), info()).await,
                None => Ok(None),
            };
        }
    };
    Ok(code.map(ValidationCode::from))
}

fn finite(limit: Option<f64>) -> Option<f64> {
    limit.filter(|limit| limit.is_finite())
}

fn validate_string(field: Option<&Field>, value: &Bson) -> Option<&'static str> {
    let Bson::String(string) = value else {
        return Some(codes::NOT_A_STRING);
    };
    // JS lengths count UTF-16 units.
    #[expect(clippy::cast_precision_loss, reason = "string lengths fit in a double")]
    let length = string.encode_utf16().count() as f64;
    if field.and_then(|field| finite(field.min)).is_some_and(|min| length < min) {
        return Some(codes::STRING_TOO_SHORT);
    }
    if field.and_then(|field| finite(field.max)).is_some_and(|max| length > max) {
        return Some(codes::STRING_TOO_LONG);
    }
    if field.and_then(|field| field.allowed_values.as_ref()).is_some_and(|values| !values.contains(string)) {
        return Some(codes::NOT_AN_ALLOWED_VALUE);
    }
    (string.is_empty() && !field.is_some_and(|field| field.optional)).then_some(codes::REQUIRED)
}

fn validate_number(field: Option<&Field>, value: &Bson) -> Option<&'static str> {
    let Some(number) = js::as_number(value).filter(|number| number.is_finite()) else {
        return Some(codes::NOT_A_NUMBER);
    };
    if field.and_then(|field| finite(field.min)).is_some_and(|min| number < min) {
        return Some(codes::NUMBER_TOO_SMALL);
    }
    field.and_then(|field| finite(field.max)).is_some_and(|max| number > max).then_some(codes::NUMBER_TOO_BIG)
}

/// The JS regex: `\s` and `.` written out with the characters JS gives them.
static EMAIL: LazyLock<Option<Regex>> = LazyLock::new(|| {
    let space = r"\t\n\x0B\x0C\r \x{A0}\x{1680}\x{2000}-\x{200A}\x{2028}\x{2029}\x{202F}\x{205F}\x{3000}\x{FEFF}";
    let atom = format!(r#"[^<>()\[\]\\.,;:{space}@"]+"#);
    let local = format!(r#"(?:{atom}(?:\.{atom})*|"[^\n\r\x{{2028}}\x{{2029}}]+")"#);
    let domain = r"(?:\[[0-9]{1,3}\.[0-9]{1,3}\.[0-9]{1,3}\.[0-9]{1,3}\]|(?:[a-zA-Z0-9-]+\.)+[a-zA-Z]{2,})";
    Regex::new(&format!("^{local}@{domain}$")).ok()
});

/// Like JS, falsy values other than `''` (`0`, `false`) pass.
fn validate_email(optional: bool, value: &Bson) -> Option<&'static str> {
    if value.as_str() == Some("") && !optional {
        return Some(codes::REQUIRED);
    }
    if js::is_falsy(value) {
        return None;
    }
    let Bson::String(string) = value else {
        return Some(codes::NOT_A_STRING);
    };
    let valid = EMAIL.as_ref().is_some_and(|email| email.is_match(string));
    (!valid).then_some(codes::NOT_AN_EMAIL)
}
