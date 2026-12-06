//! JS helpers that Orionjs apps' output depends on: how a number is written, and
//! `hashObject` of `@orion-js/helpers`.

use serde_json::Value;
use sha2::{Digest, Sha256};

/// `String(value)` in JS (`Number.prototype.toString`): `3` for `3.0`, `1e+21`, `1e-7`.
pub fn number_to_string(value: f64) -> String {
    if value.is_nan() {
        return "NaN".to_string();
    }
    if value.is_infinite() {
        return if value > 0.0 { "Infinity" } else { "-Infinity" }.to_string();
    }
    if value == 0.0 {
        return "0".to_string();
    }
    if (1e-6..1e21).contains(&value.abs()) {
        return value.to_string();
    }
    // Rust writes `1e21` and `1.5e-7`; JS writes `1e+21` and `1.5e-7`.
    let scientific = format!("{value:e}");
    match scientific.split_once('e') {
        Some((mantissa, exponent)) if !exponent.starts_with('-') => format!("{mantissa}e+{exponent}"),
        _ => scientific,
    }
}

/// `hashObject` of `@orion-js/helpers`: the sha256 (hex) of a string that lists object keys in
/// order with the hashes of their values. `null` is also JS' `undefined`, and a date is its
/// ISO string (as dates are in JSON).
pub fn hash_object(value: &Value) -> String {
    hex(&Sha256::digest(object_to_string(value).as_bytes()))
}

fn object_to_string(value: &Value) -> String {
    match value {
        Value::Null => "null".to_string(),
        Value::String(text) => text.clone(),
        Value::Bool(value) => value.to_string(),
        Value::Number(number) => match (number.as_i64(), number.as_u64()) {
            (Some(integer), _) => integer.to_string(),
            (None, Some(integer)) => integer.to_string(),
            _ => number_to_string(number.as_f64().unwrap_or(f64::NAN)),
        },
        Value::Array(items) => format!("[{}]", items.iter().map(hash_object).collect::<Vec<_>>().join(",")),
        Value::Object(fields) => {
            let mut keys: Vec<&String> = fields.keys().collect();
            keys.sort_unstable();
            let fields: Vec<String> = keys.into_iter().map(|key| format!("{key}:{}", hash_object(&fields[key]))).collect();
            format!("{{{}}}", fields.join(","))
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::with_capacity(bytes.len() * 2), |mut hex, byte| {
        let _ = write!(hex, "{byte:02x}");
        hex
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{hash_object, number_to_string};

    #[test]
    fn writes_numbers_like_js() {
        assert_eq!(number_to_string(1.5), "1.5");
        assert_eq!(number_to_string(3.0), "3");
        assert_eq!(number_to_string(-0.0), "0");
        assert_eq!(number_to_string(1e21), "1e+21");
        assert_eq!(number_to_string(1.5e300), "1.5e+300");
        assert_eq!(number_to_string(1e-7), "1e-7");
        assert_eq!(number_to_string(1.5e-7), "1.5e-7");
        assert_eq!(number_to_string(0.000_001), "0.000001");
        assert_eq!(number_to_string(123_456_789_012_345_680_000.0), "123456789012345680000");
        assert_eq!(number_to_string(0.1 + 0.2), "0.30000000000000004");
        assert_eq!(number_to_string(f64::NAN), "NaN");
    }

    /// Hashes `hashObject` of `@orion-js/helpers` gives.
    #[test]
    fn hashes_objects_like_orionjs() {
        let paginated = json!({"modelName": null, "userId": "user-1", "params": {"page": 1, "limit": 20, "filter": "a"}});
        assert_eq!(hash_object(&paginated), "b0222fd71df570535d1577272dc5b1a32084a0c477c240cd1ad3ef507d66d226");
        assert_eq!(hash_object(&json!([1.5, true, null, "x"])), "fa9659ceaeabfcc90da7ff7a8aa2bbd970ea4530db8df9b7235d9dda662e0573");
    }
}
