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

/// `write_str` and `write_char` of a writer that can't fail: a `String`, or a
/// [`JsonEscaped`] one.
pub(crate) trait Out: Write {
    fn put(&mut self, text: &str) {
        let _ = self.write_str(text);
    }

    fn put_char(&mut self, character: char) {
        let _ = self.write_char(character);
    }
}

impl<W: Write + ?Sized> Out for W {}

/// Writes into a `String` as the contents of a JSON string, so the text goes into a JSON body
/// without a second copy.
pub(crate) struct JsonEscaped<'a>(pub &'a mut String);

impl Write for JsonEscaped<'_> {
    fn write_str(&mut self, text: &str) -> std::fmt::Result {
        for character in text.chars() {
            self.write_char(character)?;
        }
        Ok(())
    }

    fn write_char(&mut self, character: char) -> std::fmt::Result {
        match character {
            '"' => self.0.push_str("\\\""),
            '\\' => self.0.push_str("\\\\"),
            '\n' => self.0.push_str("\\n"),
            '\r' => self.0.push_str("\\r"),
            '\t' => self.0.push_str("\\t"),
            character if (character as u32) < 0x20 => {
                write!(self.0, "\\u{:04x}", character as u32)?;
            }
            character => self.0.push(character),
        }
        Ok(())
    }
}

pub(crate) fn write_value<W: Out + ?Sized>(output: &mut W, value: &Bson) {
    match value {
        Bson::Null => output.put("null"),
        Bson::Undefined => output.put("undefined"),
        Bson::Boolean(value) => output.put(if *value { "true" } else { "false" }),
        Bson::Int32(value) => write!(output, "{value}").unwrap_or_default(),
        Bson::Int64(value) => write!(output, "{value}").unwrap_or_default(),
        Bson::Double(value) => output.put(&format_number(*value)),
        Bson::String(value) => write_string(output, value),
        Bson::DateTime(date) => {
            write!(output, "new Date(\"{}\")", to_iso_string(date.timestamp_millis())).unwrap_or_default();
        }
        Bson::RegularExpression(regex) => {
            output.put("new RegExp(");
            write_string(output, &regex.pattern);
            output.put(", ");
            write_string(output, &regex.options);
            output.put_char(')');
        }
        Bson::Array(items) => {
            output.put_char('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    output.put_char(',');
                }
                write_value(output, item);
            }
            output.put_char(']');
        }
        Bson::Document(document) => write_document(output, document),
        Bson::ObjectId(id) => write_string(output, &id.to_hex()),
        other => write_json(output, &other.clone().into_relaxed_extjson()),
    }
}

fn write_document<W: Out + ?Sized>(output: &mut W, document: &Document) {
    output.put_char('{');
    for (index, (key, value)) in document.iter().enumerate() {
        if index > 0 {
            output.put_char(',');
        }
        write_string(output, key);
        output.put_char(':');
        write_value(output, value);
    }
    output.put_char('}');
}

fn write_json<W: Out + ?Sized>(output: &mut W, value: &serde_json::Value) {
    match value {
        serde_json::Value::String(value) => write_string(output, value),
        serde_json::Value::Array(items) => {
            output.put_char('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    output.put_char(',');
                }
                write_json(output, item);
            }
            output.put_char(']');
        }
        serde_json::Value::Object(entries) => {
            output.put_char('{');
            for (index, (key, item)) in entries.iter().enumerate() {
                if index > 0 {
                    output.put_char(',');
                }
                write_string(output, key);
                output.put_char(':');
                write_json(output, item);
            }
            output.put_char('}');
        }
        other => output.put(&other.to_string()),
    }
}

/// `JSON.stringify` of a string, then serialize-javascript's escaping of `<`, `>`, `/`,
/// U+2028 and U+2029.
pub(crate) fn write_string<W: Out + ?Sized>(output: &mut W, value: &str) {
    output.put_char('"');
    for character in value.chars() {
        match character {
            '"' => output.put("\\\""),
            '\\' => output.put("\\\\"),
            '\u{8}' => output.put("\\b"),
            '\u{c}' => output.put("\\f"),
            '\n' => output.put("\\n"),
            '\r' => output.put("\\r"),
            '\t' => output.put("\\t"),
            '<' => output.put("\\u003C"),
            '>' => output.put("\\u003E"),
            '/' => output.put("\\u002F"),
            '\u{2028}' => output.put("\\u2028"),
            '\u{2029}' => output.put("\\u2029"),
            character if (character as u32) < 0x20 => {
                write!(output, "\\u{:04x}", character as u32).unwrap_or_default();
            }
            character => output.put_char(character),
        }
    }
    output.put_char('"');
}

/// `Number.prototype.toString`, with `JSON.stringify`'s `null` for NaN and
/// serialize-javascript's `Infinity` / `-Infinity`.
pub(crate) fn format_number(value: f64) -> String {
    if value.is_nan() {
        return "null".to_string();
    }
    orionrs_core::js::number_to_string(value)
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
