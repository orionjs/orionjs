//! What JavaScript does to values where `@orion-js/schema` relies on it: `String(value)`,
//! `Number(string)`, `trim()`, truthiness, the order of object keys, and how the Node MongoDB
//! driver stores numbers. Dates are in `date`.

use bson::{Bson, Document};
use serde_json::Value;

use crate::date;

/// A JS number as the Node driver stores it: an int32 when it is an integer that fits (not
/// `-0`), a double otherwise.
#[expect(clippy::cast_possible_truncation, clippy::float_cmp, reason = "checked to be an integer in the int32 range")]
pub(crate) fn number(value: f64) -> Bson {
    let is_int32 = value.trunc() == value && value >= f64::from(i32::MIN) && value <= f64::from(i32::MAX);
    if is_int32 && !(value == 0.0 && value.is_sign_negative()) {
        return Bson::Int32(value as i32);
    }
    Bson::Double(value)
}

/// The value of a JS number (`typeof value === 'number'`).
#[expect(clippy::cast_precision_loss, reason = "JS numbers are doubles")]
pub(crate) fn as_number(value: &Bson) -> Option<f64> {
    match value {
        Bson::Int32(value) => Some(f64::from(*value)),
        Bson::Int64(value) => Some(*value as f64),
        Bson::Double(value) => Some(*value),
        _ => None,
    }
}

/// `Number.isInteger(value)`.
#[expect(clippy::float_cmp, reason = "an integer is exactly its truncation")]
pub(crate) fn is_integer(value: &Bson) -> bool {
    as_number(value).is_some_and(|value| value.is_finite() && value.trunc() == value)
}

/// `isNil(value)`: `undefined` (a missing key) or `null`.
pub(crate) fn is_nil(value: Option<&Bson>) -> bool {
    matches!(value, None | Some(Bson::Null | Bson::Undefined))
}

/// `!value`.
pub(crate) fn is_falsy(value: &Bson) -> bool {
    match value {
        Bson::Null | Bson::Undefined | Bson::Boolean(false) => true,
        Bson::String(value) => value.is_empty(),
        value => as_number(value).is_some_and(|number| number == 0.0 || number.is_nan()),
    }
}

/// `!value` for a JSON value.
pub(crate) fn is_falsy_json(value: &Value) -> bool {
    match value {
        Value::Null | Value::Bool(false) => true,
        Value::String(value) => value.is_empty(),
        Value::Number(number) => number.as_f64() == Some(0.0),
        _ => false,
    }
}

/// Values as JS has them: numbers stored like the Node driver does and object keys in JS order.
pub(crate) fn normalize(value: Bson) -> Bson {
    match value {
        Bson::Document(document) => Bson::Document(normalize_document(document)),
        Bson::Array(items) => Bson::Array(items.into_iter().map(normalize).collect()),
        value => as_number(&value).map_or(value, number),
    }
}

fn normalize_document(document: Document) -> Document {
    let mut entries: Vec<(String, Bson)> = document.into_iter().map(|(key, value)| (key, normalize(value))).collect();
    sort_keys(&mut entries);
    entries.into_iter().collect()
}

/// Array-index keys (`"0"`, `"12"`) go first in a JS object, in numeric order.
fn array_index(key: &str) -> Option<u32> {
    if key.is_empty() || (key.len() > 1 && key.starts_with('0')) || !key.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    key.parse::<u32>().ok().filter(|index| *index != u32::MAX)
}

/// Sorts entries like `Object.keys` lists them: array indexes ascending, then the rest in
/// insertion order.
pub(crate) fn sort_keys<T>(entries: &mut [(String, T)]) {
    if entries.iter().any(|(key, _)| array_index(key).is_some()) {
        entries.sort_by_key(|(key, _)| array_index(key).map_or((1, 0), |index| (0, index)));
    }
}

/// The keys of a document like `Object.keys`.
pub(crate) fn keys(document: &Document) -> Vec<&str> {
    let mut keys: Vec<(String, &str)> = document.keys().map(|key| (key.clone(), key.as_str())).collect();
    sort_keys(&mut keys);
    keys.into_iter().map(|(_, key)| key).collect()
}

/// `object[key] = value`: a new key goes last, an existing one keeps its place.
pub(crate) fn assign<T>(entries: &mut Vec<(String, T)>, key: String, value: T) {
    match entries.iter_mut().find(|(existing, _)| *existing == key) {
        Some(entry) => entry.1 = value,
        None => entries.push((key, value)),
    }
}

/// `String(value)`. Dates print in UTC, as in a Node process with `TZ=UTC`.
pub(crate) fn to_string(value: &Bson) -> String {
    match value {
        Bson::String(value) => value.clone(),
        Bson::Boolean(value) => value.to_string(),
        Bson::Null => "null".into(),
        Bson::Undefined => "undefined".into(),
        Bson::Document(_) => "[object Object]".into(),
        Bson::Array(items) => items.iter().map(|item| if is_nil(Some(item)) { String::new() } else { to_string(item) }).collect::<Vec<_>>().join(","),
        Bson::DateTime(value) => date::to_string(value.timestamp_millis()),
        Bson::ObjectId(id) => id.to_hex(),
        value => as_number(value).map_or_else(|| value.to_string(), number_to_string),
    }
}

/// `String(value)` of a JSON value, for the codes validators return.
pub(crate) fn json_to_string(value: &Value) -> String {
    match value {
        Value::String(value) => value.clone(),
        Value::Number(number) => number.as_f64().map_or_else(|| number.to_string(), number_to_string),
        Value::Bool(value) => value.to_string(),
        Value::Null => "null".into(),
        Value::Object(_) => "[object Object]".into(),
        Value::Array(items) => items.iter().map(|item| if item.is_null() { String::new() } else { json_to_string(item) }).collect::<Vec<_>>().join(","),
    }
}

pub(crate) use orionrs_core::js::{number_to_string, string_to_number, trim};
