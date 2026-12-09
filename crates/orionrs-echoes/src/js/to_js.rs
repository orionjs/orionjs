//! The `serialize-javascript` text of a `Serialize` value, written as it is serialized, without
//! the `Bson` tree [`super::serialize`] reads: a large answer is held once, as text, instead of
//! as a tree many times its size.
//!
//! It writes what `serialize(&to_bson_with_dates(value))` writes, which is `bson::to_bson(value)` but
//! for `orionrs_mongo::date`: it presents itself as human readable like `bson`'s serializer (a
//! `uuid::Uuid` is a string), the values BSON writes as Extended JSON (dates, ObjectIds,
//! `Bson::Undefined`, the `bson` types inside a `Bson`) go through `bson` itself, and the ISO
//! string of an `orionrs_mongo::date` is a `new Date(...)`.

use std::fmt::Display;

use orionrs_pulse::bson::{self, Bson, Document};
use serde::ser::{self, Serialize};

use super::serialize::{JsonEscaped, Out, format_number, write_string, write_value};
use orionrs_mongo::date::{NEWTYPE as DATE_NEWTYPE, newtype_date, to_bson_with_dates as to_js_bson};

/// Why a value can't be written: what `bson::to_bson` would refuse.
#[derive(Debug)]
pub struct ToJsError(String);

impl Display for ToJsError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for ToJsError {}

impl ser::Error for ToJsError {
    fn custom<T: Display>(message: T) -> Self {
        Self(message.to_string())
    }
}

impl From<bson::ser::Error> for ToJsError {
    fn from(error: bson::ser::Error) -> Self {
        Self(error.to_string())
    }
}

/// `serialize(&to_js_bson(value)?)`, without the `Bson` tree.
pub fn to_js_string<T: Serialize + ?Sized>(value: &T) -> Result<String, ToJsError> {
    let mut output = String::new();
    value.serialize(JsSerializer { output: &mut output })?;
    Ok(output)
}

/// `{"result":"…"}`, the answer of a request echo, with the text written straight into the
/// JSON string: the result is held once more, as text, not as a `Bson` tree, a text and a
/// JSON `Value`.
pub(crate) fn result_body<T: Serialize + ?Sized>(value: &T) -> Result<String, ToJsError> {
    let mut body = String::from("{\"result\":\"");
    value.serialize(JsSerializer { output: &mut JsonEscaped(&mut body) })?;
    body.push_str("\"}");
    Ok(body)
}

struct JsSerializer<'a, W: Out> {
    output: &'a mut W,
}

/// A value `bson` serializes itself: written from the `Bson` it makes.
fn write_bson<W: Out>(output: &mut W, value: bson::ser::Result<Bson>) -> Result<(), ToJsError> {
    write_value(output, &value?);
    Ok(())
}

/// A map key, as `bson` reads it: a string or an error.
fn key_string<T: Serialize + ?Sized>(key: &T) -> Result<String, ToJsError> {
    match bson::to_bson(key)? {
        Bson::String(key) => Ok(key),
        other => Err(ToJsError(format!("Invalid map key type: {other:?}"))),
    }
}

impl<'a, W: Out> ser::Serializer for JsSerializer<'a, W> {
    type Ok = ();
    type Error = ToJsError;
    type SerializeSeq = Sequence<'a, W>;
    type SerializeTuple = Sequence<'a, W>;
    type SerializeTupleStruct = Sequence<'a, W>;
    type SerializeTupleVariant = Sequence<'a, W>;
    type SerializeMap = Object<'a, W>;
    type SerializeStruct = Object<'a, W>;
    type SerializeStructVariant = Object<'a, W>;

    fn is_human_readable(&self) -> bool {
        true
    }

    fn serialize_bool(self, value: bool) -> Result<(), ToJsError> {
        self.output.put(if value { "true" } else { "false" });
        Ok(())
    }

    fn serialize_i8(self, value: i8) -> Result<(), ToJsError> {
        self.serialize_i64(i64::from(value))
    }

    fn serialize_i16(self, value: i16) -> Result<(), ToJsError> {
        self.serialize_i64(i64::from(value))
    }

    fn serialize_i32(self, value: i32) -> Result<(), ToJsError> {
        self.serialize_i64(i64::from(value))
    }

    fn serialize_i64(self, value: i64) -> Result<(), ToJsError> {
        let _ = write!(self.output, "{value}");
        Ok(())
    }

    fn serialize_u8(self, value: u8) -> Result<(), ToJsError> {
        self.serialize_i64(i64::from(value))
    }

    fn serialize_u16(self, value: u16) -> Result<(), ToJsError> {
        self.serialize_i64(i64::from(value))
    }

    fn serialize_u32(self, value: u32) -> Result<(), ToJsError> {
        self.serialize_i64(i64::from(value))
    }

    fn serialize_u64(self, value: u64) -> Result<(), ToJsError> {
        match i64::try_from(value) {
            Ok(value) => self.serialize_i64(value),
            // What `bson` answers: it has no unsigned integers.
            Err(_) => write_bson(self.output, bson::Serializer::new().serialize_u64(value)),
        }
    }

    fn serialize_f32(self, value: f32) -> Result<(), ToJsError> {
        self.serialize_f64(f64::from(value))
    }

    fn serialize_f64(self, value: f64) -> Result<(), ToJsError> {
        self.output.put(&format_number(value));
        Ok(())
    }

    fn serialize_char(self, value: char) -> Result<(), ToJsError> {
        write_string(self.output, value.encode_utf8(&mut [0; 4]));
        Ok(())
    }

    fn serialize_str(self, value: &str) -> Result<(), ToJsError> {
        write_string(self.output, value);
        Ok(())
    }

    fn serialize_bytes(self, value: &[u8]) -> Result<(), ToJsError> {
        write_bson(self.output, bson::Serializer::new().serialize_bytes(value))
    }

    fn serialize_none(self) -> Result<(), ToJsError> {
        self.output.put("null");
        Ok(())
    }

    fn serialize_some<T: Serialize + ?Sized>(self, value: &T) -> Result<(), ToJsError> {
        value.serialize(self)
    }

    fn serialize_unit(self) -> Result<(), ToJsError> {
        self.serialize_none()
    }

    fn serialize_unit_struct(self, _name: &'static str) -> Result<(), ToJsError> {
        self.serialize_none()
    }

    fn serialize_unit_variant(self, _name: &'static str, _index: u32, variant: &'static str) -> Result<(), ToJsError> {
        self.serialize_str(variant)
    }

    fn serialize_newtype_struct<T: Serialize + ?Sized>(self, name: &'static str, value: &T) -> Result<(), ToJsError> {
        // An `orionrs_mongo::date`, whose ISO string is a JS `Date`.
        if name == DATE_NEWTYPE {
            return write_bson(self.output, newtype_date(value));
        }
        // A `bson::Uuid`, which `bson`'s serializer turns from its string into a Binary. Its
        // other newtypes are special only when it isn't human readable.
        if name == "$__bson_private_uuid" {
            return write_bson(self.output, bson::Serializer::new().serialize_newtype_struct(name, value));
        }
        value.serialize(self)
    }

    fn serialize_newtype_variant<T: Serialize + ?Sized>(
        self,
        _name: &'static str,
        _index: u32,
        variant: &'static str,
        value: &T,
    ) -> Result<(), ToJsError> {
        self.output.put_char('{');
        write_string(self.output, variant);
        self.output.put_char(':');
        value.serialize(JsSerializer { output: &mut *self.output })?;
        self.output.put_char('}');
        Ok(())
    }

    fn serialize_seq(self, _len: Option<usize>) -> Result<Sequence<'a, W>, ToJsError> {
        self.output.put_char('[');
        Ok(Sequence { output: self.output, first: true, suffix: "]" })
    }

    fn serialize_tuple(self, len: usize) -> Result<Sequence<'a, W>, ToJsError> {
        self.serialize_seq(Some(len))
    }

    fn serialize_tuple_struct(self, _name: &'static str, len: usize) -> Result<Sequence<'a, W>, ToJsError> {
        self.serialize_seq(Some(len))
    }

    fn serialize_tuple_variant(
        self,
        _name: &'static str,
        _index: u32,
        variant: &'static str,
        _len: usize,
    ) -> Result<Sequence<'a, W>, ToJsError> {
        self.output.put_char('{');
        write_string(self.output, variant);
        self.output.put(":[");
        Ok(Sequence { output: self.output, first: true, suffix: "]}" })
    }

    fn serialize_map(self, _len: Option<usize>) -> Result<Object<'a, W>, ToJsError> {
        Ok(Object::new(self.output, ""))
    }

    fn serialize_struct(self, _name: &'static str, _len: usize) -> Result<Object<'a, W>, ToJsError> {
        Ok(Object::new(self.output, ""))
    }

    fn serialize_struct_variant(
        self,
        _name: &'static str,
        _index: u32,
        variant: &'static str,
        _len: usize,
    ) -> Result<Object<'a, W>, ToJsError> {
        self.output.put_char('{');
        write_string(self.output, variant);
        self.output.put_char(':');
        Ok(Object::new(self.output, "}"))
    }
}

struct Sequence<'a, W: Out> {
    output: &'a mut W,
    first: bool,
    suffix: &'static str,
}

impl<W: Out> Sequence<'_, W> {
    fn item<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), ToJsError> {
        if !std::mem::take(&mut self.first) {
            self.output.put_char(',');
        }
        value.serialize(JsSerializer { output: &mut *self.output })
    }

    fn close(self) {
        self.output.put(self.suffix);
    }
}

impl<W: Out> ser::SerializeSeq for Sequence<'_, W> {
    type Ok = ();
    type Error = ToJsError;

    fn serialize_element<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), ToJsError> {
        self.item(value)
    }

    fn end(self) -> Result<(), ToJsError> {
        self.close();
        Ok(())
    }
}

impl<W: Out> ser::SerializeTuple for Sequence<'_, W> {
    type Ok = ();
    type Error = ToJsError;

    fn serialize_element<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), ToJsError> {
        self.item(value)
    }

    fn end(self) -> Result<(), ToJsError> {
        self.close();
        Ok(())
    }
}

impl<W: Out> ser::SerializeTupleStruct for Sequence<'_, W> {
    type Ok = ();
    type Error = ToJsError;

    fn serialize_field<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), ToJsError> {
        self.item(value)
    }

    fn end(self) -> Result<(), ToJsError> {
        self.close();
        Ok(())
    }
}

impl<W: Out> ser::SerializeTupleVariant for Sequence<'_, W> {
    type Ok = ();
    type Error = ToJsError;

    fn serialize_field<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), ToJsError> {
        self.item(value)
    }

    fn end(self) -> Result<(), ToJsError> {
        self.close();
        Ok(())
    }
}

/// A map or a struct. Its first key decides how it is written: an object streamed as it goes,
/// or, when the key starts with `$` (Extended JSON: `{"$date": ...}`, `{"$oid": ...}`), a
/// document `bson` converts like `to_bson` does, back into a date or an ObjectId.
struct Object<'a, W: Out> {
    output: &'a mut W,
    state: ObjectState,
    suffix: &'static str,
}

enum ObjectState {
    Empty,
    Streaming,
    Bson { document: Document, key: Option<String> },
}

impl<'a, W: Out> Object<'a, W> {
    fn new(output: &'a mut W, suffix: &'static str) -> Self {
        Self { output, state: ObjectState::Empty, suffix }
    }

    fn key(&mut self, key: String) {
        match &mut self.state {
            ObjectState::Empty if key.starts_with('$') => {
                self.state = ObjectState::Bson { document: Document::new(), key: Some(key) };
            }
            ObjectState::Bson { key: next, .. } => *next = Some(key),
            state => {
                let first = matches!(state, ObjectState::Empty);
                *state = ObjectState::Streaming;
                self.output.put_char(if first { '{' } else { ',' });
                write_string(self.output, &key);
                self.output.put_char(':');
            }
        }
    }

    fn value<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), ToJsError> {
        match &mut self.state {
            ObjectState::Bson { document, key } => {
                document.insert(key.take().unwrap_or_default(), to_js_bson(value)?);
                Ok(())
            }
            _ => value.serialize(JsSerializer { output: &mut *self.output }),
        }
    }

    fn close(self) -> Result<(), ToJsError> {
        match self.state {
            ObjectState::Empty => self.output.put("{}"),
            ObjectState::Streaming => self.output.put_char('}'),
            // `to_bson` of the document runs `bson`'s Extended JSON conversion.
            ObjectState::Bson { document, .. } => write_bson(self.output, bson::to_bson(&document))?,
        }
        self.output.put(self.suffix);
        Ok(())
    }
}

impl<W: Out> ser::SerializeMap for Object<'_, W> {
    type Ok = ();
    type Error = ToJsError;

    fn serialize_key<T: Serialize + ?Sized>(&mut self, key: &T) -> Result<(), ToJsError> {
        self.key(key_string(key)?);
        Ok(())
    }

    fn serialize_value<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), ToJsError> {
        self.value(value)
    }

    fn end(self) -> Result<(), ToJsError> {
        self.close()
    }
}

impl<W: Out> ser::SerializeStruct for Object<'_, W> {
    type Ok = ();
    type Error = ToJsError;

    fn serialize_field<T: Serialize + ?Sized>(&mut self, key: &'static str, value: &T) -> Result<(), ToJsError> {
        self.key(key.to_string());
        self.value(value)
    }

    fn end(self) -> Result<(), ToJsError> {
        self.close()
    }
}

impl<W: Out> ser::SerializeStructVariant for Object<'_, W> {
    type Ok = ();
    type Error = ToJsError;

    fn serialize_field<T: Serialize + ?Sized>(&mut self, key: &'static str, value: &T) -> Result<(), ToJsError> {
        self.key(key.to_string());
        self.value(value)
    }

    fn end(self) -> Result<(), ToJsError> {
        self.close()
    }
}

#[cfg(test)]
mod tests;
