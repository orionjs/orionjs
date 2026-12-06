//! Reads what `serialize-javascript` emits for data: JSON plus `undefined`, `Infinity`,
//! `new Date(…)`, `new RegExp(…)`, `new Map(…)`, `new Set(…)`, `new URL(…)`, `BigInt(…)`
//! and `Array.prototype.slice.call(…)` for sparse arrays. Functions are not data and are
//! rejected (echoes serializes with `ignoreFunction`).

use orionrs_pulse::bson::{Bson, DateTime, Document, Regex};

use super::date::parse_iso_string;

#[derive(Debug, thiserror::Error)]
#[error("Invalid serialized echoes value at {position}: {message}")]
pub struct ParseError {
    pub position: usize,
    pub message: String,
}

/// A JS value, before mapping it to BSON.
#[derive(Debug, Clone, PartialEq)]
enum Js {
    Undefined,
    Null,
    Bool(bool),
    Number(f64),
    BigInt(String),
    String(String),
    Date(i64),
    RegExp(String, String),
    Url(String),
    Array(Vec<Js>),
    Object(Vec<(String, Js)>),
    Map(Vec<(Js, Js)>),
    Set(Vec<Js>),
}

/// Parses a serialized value. A top-level `undefined` is `Bson::Undefined`; inside objects
/// `undefined` properties are left out and inside arrays they become `null`. Maps with string
/// keys become documents (other maps, arrays of `[key, value]`), sets become arrays and URLs
/// strings. Integers become Int32 or Int64, like the MongoDB driver stores them.
pub fn parse(input: &str) -> Result<Bson, ParseError> {
    let mut parser = Parser { input, position: 0, depth: 0, sparse_slots: 0 };
    let value = parser.value()?;
    parser.whitespace();
    if parser.position != input.len() {
        return Err(parser.error("unexpected trailing characters"));
    }
    Ok(to_bson(value, true))
}

/// Deepest nesting accepted (MongoDB documents stop at 100), so the recursive parser can't
/// exhaust the stack.
const MAX_DEPTH: usize = 256;
/// Most array slots sparse arrays may expand to, in total, since `{"length": 1e9}` costs a few
/// bytes to send.
const MAX_SPARSE_SLOTS: usize = 100_000;

struct Parser<'a> {
    input: &'a str,
    position: usize,
    depth: usize,
    sparse_slots: usize,
}

impl Parser<'_> {
    fn error(&self, message: impl Into<String>) -> ParseError {
        ParseError { position: self.position, message: message.into() }
    }

    fn rest(&self) -> &str {
        &self.input[self.position..]
    }

    fn whitespace(&mut self) {
        let trimmed = self.rest().trim_start();
        self.position = self.input.len() - trimmed.len();
    }

    fn eat(&mut self, token: &str) -> bool {
        self.whitespace();
        if self.rest().starts_with(token) {
            self.position += token.len();
            return true;
        }
        false
    }

    fn expect(&mut self, token: &str) -> Result<(), ParseError> {
        if self.eat(token) { Ok(()) } else { Err(self.error(format!("expected `{token}`"))) }
    }

    fn value(&mut self) -> Result<Js, ParseError> {
        if self.depth >= MAX_DEPTH {
            return Err(self.error(format!("nested deeper than {MAX_DEPTH} levels")));
        }
        self.depth += 1;
        let value = self.unnested_value();
        self.depth -= 1;
        value
    }

    fn unnested_value(&mut self) -> Result<Js, ParseError> {
        self.whitespace();
        let Some(next) = self.rest().chars().next() else { return Err(self.error("unexpected end")) };
        match next {
            '{' => self.object().map(Js::Object),
            '[' => self.array().map(Js::Array),
            '"' => self.string().map(Js::String),
            '-' | '0'..='9' => self.number(),
            _ => self.keyword(),
        }
    }

    fn keyword(&mut self) -> Result<Js, ParseError> {
        const SIMPLE: [(&str, Js); 6] = [
            ("undefined", Js::Undefined),
            ("null", Js::Null),
            ("true", Js::Bool(true)),
            ("false", Js::Bool(false)),
            ("Infinity", Js::Number(f64::INFINITY)),
            ("NaN", Js::Number(f64::NAN)),
        ];
        for (token, value) in SIMPLE {
            if self.eat(token) {
                return Ok(value);
            }
        }
        if self.eat("new Date(") {
            let iso = self.string()?;
            self.expect(")")?;
            let ms = parse_iso_string(&iso).ok_or_else(|| self.error(format!("invalid date \"{iso}\"")))?;
            return Ok(Js::Date(ms));
        }
        if self.eat("new RegExp(") {
            let source = self.string()?;
            self.expect(",")?;
            self.whitespace();
            let flags = self.string()?;
            self.expect(")")?;
            return Ok(Js::RegExp(source, flags));
        }
        if self.eat("new Map(") {
            let entries = self.array()?;
            self.expect(")")?;
            return entries
                .into_iter()
                .map(|entry| match entry {
                    Js::Array(mut pair) if pair.len() == 2 => {
                        let value = pair.pop().unwrap_or(Js::Undefined);
                        Ok((pair.pop().unwrap_or(Js::Undefined), value))
                    }
                    _ => Err(self.error("invalid Map entry")),
                })
                .collect::<Result<_, _>>()
                .map(Js::Map);
        }
        if self.eat("new Set(") {
            let values = self.array()?;
            self.expect(")")?;
            return Ok(Js::Set(values));
        }
        if self.eat("new URL(") {
            let url = self.string()?;
            self.expect(")")?;
            return Ok(Js::Url(url));
        }
        if self.eat("BigInt(") {
            self.whitespace();
            let digits = self.string()?;
            self.expect(")")?;
            return Ok(Js::BigInt(digits));
        }
        if self.eat("Array.prototype.slice.call(") {
            self.whitespace();
            let object = self.object()?;
            self.expect(")")?;
            return self.sparse_array(object);
        }
        Err(self.error("unsupported value"))
    }

    fn sparse_array(&mut self, object: Vec<(String, Js)>) -> Result<Js, ParseError> {
        let length = object
            .iter()
            .find(|(key, _)| key == "length")
            .and_then(|(_, value)| match value {
                #[expect(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "non-negative and integral; `as` saturates huge lengths, rejected below"
                )]
                Js::Number(length) if *length >= 0.0 && length.fract() == 0.0 => Some(*length as usize),
                _ => None,
            })
            .ok_or_else(|| self.error("sparse array without length"))?;
        self.sparse_slots = self.sparse_slots.saturating_add(length);
        if self.sparse_slots > MAX_SPARSE_SLOTS {
            return Err(self.error(format!("sparse arrays longer than {MAX_SPARSE_SLOTS} items in total")));
        }
        let mut items = vec![Js::Undefined; length];
        for (key, value) in object {
            if let Ok(index) = key.parse::<usize>()
                && index < length
            {
                items[index] = value;
            }
        }
        Ok(Js::Array(items))
    }

    fn object(&mut self) -> Result<Vec<(String, Js)>, ParseError> {
        self.expect("{")?;
        let mut entries = Vec::new();
        if self.eat("}") {
            return Ok(entries);
        }
        loop {
            self.whitespace();
            let key = self.string()?;
            self.expect(":")?;
            let value = self.value()?;
            entries.push((key, value));
            if self.eat("}") {
                return Ok(entries);
            }
            self.expect(",")?;
        }
    }

    fn array(&mut self) -> Result<Vec<Js>, ParseError> {
        self.expect("[")?;
        let mut items = Vec::new();
        if self.eat("]") {
            return Ok(items);
        }
        loop {
            items.push(self.value()?);
            if self.eat("]") {
                return Ok(items);
            }
            self.expect(",")?;
        }
    }

    fn number(&mut self) -> Result<Js, ParseError> {
        if self.eat("-Infinity") {
            return Ok(Js::Number(f64::NEG_INFINITY));
        }
        let length = self
            .rest()
            .find(|character: char| !matches!(character, '0'..='9' | '-' | '+' | '.' | 'e' | 'E'))
            .unwrap_or(self.rest().len());
        let text = &self.rest()[..length];
        let number = text.parse::<f64>().map_err(|_| self.error(format!("invalid number {text}")))?;
        self.position += length;
        Ok(Js::Number(number))
    }

    /// A JSON string.
    fn string(&mut self) -> Result<String, ParseError> {
        if !self.rest().starts_with('"') {
            return Err(self.error("expected a string"));
        }
        self.position += 1;
        let mut result = String::new();
        loop {
            let rest = self.rest();
            let Some(end) = rest.find(['"', '\\']) else { return Err(self.error("unterminated string")) };
            result.push_str(&rest[..end]);
            self.position += end;
            if self.rest().starts_with('"') {
                self.position += 1;
                return Ok(result);
            }
            self.position += 1;
            let escape = self.rest().chars().next().ok_or_else(|| self.error("unterminated escape"))?;
            self.position += 1;
            match escape {
                '"' | '\\' | '/' => result.push(escape),
                'b' => result.push('\u{8}'),
                'f' => result.push('\u{c}'),
                'n' => result.push('\n'),
                'r' => result.push('\r'),
                't' => result.push('\t'),
                'u' => result.push(self.unicode_escape()?),
                other => return Err(self.error(format!("invalid escape \\{other}"))),
            }
        }
    }

    fn hex4(&mut self) -> Result<u32, ParseError> {
        let digits = self.rest().get(..4).ok_or_else(|| self.error("invalid unicode escape"))?;
        let value = u32::from_str_radix(digits, 16).map_err(|_| self.error("invalid unicode escape"))?;
        self.position += 4;
        Ok(value)
    }

    fn unicode_escape(&mut self) -> Result<char, ParseError> {
        let first = self.hex4()?;
        if (0xD800..0xDC00).contains(&first) && self.rest().starts_with("\\u") {
            let saved = self.position;
            self.position += 2;
            let second = self.hex4()?;
            if (0xDC00..0xE000).contains(&second) {
                let code = 0x10000 + ((first - 0xD800) << 10) + (second - 0xDC00);
                return Ok(char::from_u32(code).unwrap_or('\u{FFFD}'));
            }
            self.position = saved;
        }
        Ok(char::from_u32(first).unwrap_or('\u{FFFD}'))
    }
}

/// The number as the JS MongoDB driver would store it: Int32 or Int64 when integral.
fn number_to_bson(value: f64) -> Bson {
    const MAX_SAFE: f64 = 9_007_199_254_740_991.0;
    if value.fract() != 0.0
        || !value.is_finite()
        || value.abs() > MAX_SAFE
        || (value == 0.0 && value.is_sign_negative())
    {
        return Bson::Double(value);
    }
    #[expect(clippy::cast_possible_truncation, reason = "integral and within ±2^53, so exact in i64")]
    let integer = value as i64;
    match i32::try_from(integer) {
        Ok(small) => Bson::Int32(small),
        Err(_) => Bson::Int64(integer),
    }
}

fn to_document(entries: impl IntoIterator<Item = (String, Js)>) -> Document {
    entries
        .into_iter()
        .filter(|(_, value)| *value != Js::Undefined)
        .map(|(key, value)| (key, to_bson(value, false)))
        .collect()
}

fn to_bson(value: Js, top_level: bool) -> Bson {
    match value {
        Js::Undefined if top_level => Bson::Undefined,
        Js::Undefined | Js::Null => Bson::Null,
        Js::Bool(value) => Bson::Boolean(value),
        Js::Number(value) => number_to_bson(value),
        Js::BigInt(digits) => digits.parse::<i64>().map(Bson::Int64).unwrap_or(Bson::String(digits)),
        Js::String(value) | Js::Url(value) => Bson::String(value),
        Js::Date(ms) => Bson::DateTime(DateTime::from_millis(ms)),
        Js::RegExp(pattern, flags) => {
            let mut options: Vec<char> = flags.chars().collect();
            options.sort_unstable();
            Bson::RegularExpression(Regex { pattern, options: options.into_iter().collect() })
        }
        Js::Array(items) | Js::Set(items) => {
            Bson::Array(items.into_iter().map(|item| to_bson(item, false)).collect())
        }
        Js::Object(entries) => Bson::Document(to_document(entries)),
        Js::Map(entries) => {
            if entries.iter().all(|(key, _)| matches!(key, Js::String(_))) {
                let entries = entries.into_iter().map(|(key, value)| match key {
                    Js::String(key) => (key, value),
                    _ => unreachable!("checked above"),
                });
                Bson::Document(to_document(entries))
            } else {
                Bson::Array(
                    entries
                        .into_iter()
                        .map(|(key, value)| Bson::Array(vec![to_bson(key, false), to_bson(value, false)]))
                        .collect(),
                )
            }
        }
    }
}
