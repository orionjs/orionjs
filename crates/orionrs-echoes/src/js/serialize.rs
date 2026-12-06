//! Writes BSON values the way `serialize-javascript` writes the equivalent JS values, so
//! the JS echoes client reads them back with its `eval`-based deserializer.

use std::fmt::Write;

use orionrs_pulse::bson::{Bson, Document};

use super::date::to_iso_string;

/// `serialize(value, {ignoreFunction: true})`. Dates become `new Date("…")`, regular
/// expressions `new RegExp(…)`, `Bson::Undefined` `undefined`; ObjectIds are written as
/// their hex string (their `toJSON`) and other BSON-only types as relaxed Extended JSON.
/// A `/` in a pattern is written as is, where JS writes `\/`: both read back as the same
/// expression.
pub fn serialize(value: &Bson) -> String {
    let mut output = String::new();
    write_value(&mut output, value);
    output
}

fn write_value(output: &mut String, value: &Bson) {
    match value {
        Bson::Null => output.push_str("null"),
        Bson::Undefined => output.push_str("undefined"),
        Bson::Boolean(value) => output.push_str(if *value { "true" } else { "false" }),
        Bson::Int32(value) => write!(output, "{value}").unwrap_or_default(),
        Bson::Int64(value) => write!(output, "{value}").unwrap_or_default(),
        Bson::Double(value) => output.push_str(&format_number(*value)),
        Bson::String(value) => write_string(output, value),
        Bson::DateTime(date) => {
            write!(output, "new Date(\"{}\")", to_iso_string(date.timestamp_millis())).unwrap_or_default();
        }
        Bson::RegularExpression(regex) => {
            output.push_str("new RegExp(");
            write_string(output, &regex.pattern);
            output.push_str(", ");
            write_string(output, &regex.options);
            output.push(')');
        }
        Bson::Array(items) => {
            output.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    output.push(',');
                }
                write_value(output, item);
            }
            output.push(']');
        }
        Bson::Document(document) => write_document(output, document),
        Bson::ObjectId(id) => write_string(output, &id.to_hex()),
        other => write_json(output, &other.clone().into_relaxed_extjson()),
    }
}

fn write_document(output: &mut String, document: &Document) {
    output.push('{');
    for (index, (key, value)) in document.iter().enumerate() {
        if index > 0 {
            output.push(',');
        }
        write_string(output, key);
        output.push(':');
        write_value(output, value);
    }
    output.push('}');
}

fn write_json(output: &mut String, value: &serde_json::Value) {
    match value {
        serde_json::Value::String(value) => write_string(output, value),
        serde_json::Value::Array(items) => {
            output.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    output.push(',');
                }
                write_json(output, item);
            }
            output.push(']');
        }
        serde_json::Value::Object(entries) => {
            output.push('{');
            for (index, (key, item)) in entries.iter().enumerate() {
                if index > 0 {
                    output.push(',');
                }
                write_string(output, key);
                output.push(':');
                write_json(output, item);
            }
            output.push('}');
        }
        other => output.push_str(&other.to_string()),
    }
}

/// `JSON.stringify` of a string, then serialize-javascript's escaping of `<`, `>`, `/`,
/// U+2028 and U+2029.
fn write_string(output: &mut String, value: &str) {
    output.push('"');
    for character in value.chars() {
        match character {
            '"' => output.push_str("\\\""),
            '\\' => output.push_str("\\\\"),
            '\u{8}' => output.push_str("\\b"),
            '\u{c}' => output.push_str("\\f"),
            '\n' => output.push_str("\\n"),
            '\r' => output.push_str("\\r"),
            '\t' => output.push_str("\\t"),
            '<' => output.push_str("\\u003C"),
            '>' => output.push_str("\\u003E"),
            '/' => output.push_str("\\u002F"),
            '\u{2028}' => output.push_str("\\u2028"),
            '\u{2029}' => output.push_str("\\u2029"),
            character if (character as u32) < 0x20 => {
                write!(output, "\\u{:04x}", character as u32).unwrap_or_default();
            }
            character => output.push(character),
        }
    }
    output.push('"');
}

/// `Number.prototype.toString`, with `JSON.stringify`'s `null` for NaN and
/// serialize-javascript's `Infinity` / `-Infinity`.
pub(crate) fn format_number(value: f64) -> String {
    if value.is_nan() {
        return "null".to_string();
    }
    if value.is_infinite() {
        return if value > 0.0 { "Infinity" } else { "-Infinity" }.to_string();
    }
    if value == 0.0 {
        return "0".to_string();
    }
    let magnitude = value.abs();
    if (1e-6..1e21).contains(&magnitude) {
        return value.to_string();
    }
    // Rust writes `1e21` and `1.5e-7`; JS writes `1e+21` and `1.5e-7`.
    let scientific = format!("{value:e}");
    match scientific.split_once('e') {
        Some((mantissa, exponent)) if !exponent.starts_with('-') => format!("{mantissa}e+{exponent}"),
        _ => scientific,
    }
}

#[cfg(test)]
mod tests {
    use super::format_number;

    #[test]
    fn formats_numbers_like_js() {
        assert_eq!(format_number(1.5), "1.5");
        assert_eq!(format_number(3.0), "3");
        assert_eq!(format_number(-0.0), "0");
        assert_eq!(format_number(1e21), "1e+21");
        assert_eq!(format_number(1.5e300), "1.5e+300");
        assert_eq!(format_number(1e-7), "1e-7");
        assert_eq!(format_number(1.5e-7), "1.5e-7");
        assert_eq!(format_number(0.000_001), "0.000001");
        assert_eq!(format_number(123_456_789_012_345_680_000.0), "123456789012345680000");
        assert_eq!(format_number(0.1 + 0.2), "0.30000000000000004");
    }
}
