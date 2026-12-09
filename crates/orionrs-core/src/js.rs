//! JS helpers that Orionjs apps' output depends on: how a number is written, and
//! `hashObject` of `@orion-js/helpers`.

use serde_json::Value;
use sha2::{Digest, Sha256};

/// `String(value)` in JS (`Number.prototype.toString`): `3` for `3.0`, `1e+21`, `1e-7`. Between
/// two shortest digit strings equally close to the value it picks the even one, like V8
/// (`String(1e15 + 0.25)` is `1000000000000000.2`).
pub fn number_to_string(value: f64) -> String {
    if value == 0.0 {
        return "0".to_string();
    }
    ryu_js::Buffer::new().format(value).to_string()
}

/// The white space `trim()` and `Number()` remove.
pub(crate) fn is_js_space(character: char) -> bool {
    matches!(character, '\t' | '\n' | '\u{b}' | '\u{c}' | '\r' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'..='\u{200a}' | '\u{2028}' | '\u{2029}' | '\u{202f}' | '\u{205f}' | '\u{3000}' | '\u{feff}')
}

/// `string.trim()`.
pub fn trim(value: &str) -> &str {
    value.trim_matches(is_js_space)
}

/// `Number(string)`: decimal (with `Infinity`), `0x`, `0o` and `0b` literals; `NaN` otherwise.
pub fn string_to_number(value: &str) -> f64 {
    let value = trim(value);
    if value.is_empty() {
        return 0.0;
    }
    for (prefix, radix) in [("0x", 16), ("0X", 16), ("0o", 8), ("0O", 8), ("0b", 2), ("0B", 2)] {
        if let Some(digits) = value.strip_prefix(prefix) {
            return parse_radix(digits, radix);
        }
    }
    let (negative, unsigned) = match value.as_bytes()[0] {
        b'-' => (true, &value[1..]),
        b'+' => (false, &value[1..]),
        _ => (false, value),
    };
    let parsed = if unsigned == "Infinity" {
        f64::INFINITY
    } else if is_decimal_literal(unsigned) {
        unsigned.parse::<f64>().unwrap_or(f64::NAN)
    } else {
        return f64::NAN;
    };
    if negative { -parsed } else { parsed }
}

fn parse_radix(digits: &str, radix: u32) -> f64 {
    if digits.is_empty() {
        return f64::NAN;
    }
    digits.chars().try_fold(0.0, |total, digit| Some(total * f64::from(radix) + f64::from(digit.to_digit(radix)?))).unwrap_or(f64::NAN)
}

/// `1`, `1.`, `.5`, `1.5e-3`: what `StrUnsignedDecimalLiteral` accepts besides `Infinity`.
fn is_decimal_literal(value: &str) -> bool {
    let (mantissa, exponent) = match value.find(['e', 'E']) {
        Some(index) => (&value[..index], Some(&value[index + 1..])),
        None => (value, None),
    };
    let (integer, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let digits = |part: &str| part.bytes().all(|byte| byte.is_ascii_digit());
    let valid_mantissa = digits(integer) && digits(fraction) && !(integer.is_empty() && fraction.is_empty());
    let valid_exponent = exponent.is_none_or(|exponent| {
        let exponent = exponent.strip_prefix(['+', '-']).unwrap_or(exponent);
        !exponent.is_empty() && digits(exponent)
    });
    valid_mantissa && valid_exponent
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
        assert_eq!(number_to_string(f64::NEG_INFINITY), "-Infinity");
        // Ties between two shortest strings go to the even one, like V8 (from Node).
        let v8 = [
            (1e15 + 0.25, "1000000000000000.2"),
            (1e15 + 0.75, "1000000000000000.8"),
            (-1e15 - 0.25, "-1000000000000000.2"),
            (5e-324, "5e-324"),
            (f64::MAX, "1.7976931348623157e+308"),
            (9_007_199_254_740_994.0, "9007199254740994"),
            (4.35, "4.35"),
            (5e-7, "5e-7"),
        ];
        for (value, expected) in v8 {
            assert_eq!(number_to_string(value), expected);
        }
    }

    /// Hashes `hashObject` of `@orion-js/helpers` gives.
    #[test]
    fn hashes_objects_like_orionjs() {
        let paginated = json!({"modelName": null, "userId": "user-1", "params": {"page": 1, "limit": 20, "filter": "a"}});
        assert_eq!(hash_object(&paginated), "b0222fd71df570535d1577272dc5b1a32084a0c477c240cd1ad3ef507d66d226");
        assert_eq!(hash_object(&json!([1.5, true, null, "x"])), "fa9659ceaeabfcc90da7ff7a8aa2bbd970ea4530db8df9b7235d9dda662e0573");
    }
}
