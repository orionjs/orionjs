//! The `Bson` of a value sent to JS: what `bson::to_bson` makes (human readable, so a
//! `uuid::Uuid` is a string, as JS writes it), except that a date that is an ISO string only
//! for human readable formats (`orionrs_mongo::date`) is a date, a JS `Date` on the other side.

use orionrs_pulse::bson::{self, Bson, Document};
use serde::ser::{self, Serialize};

use super::date::parse_iso_string;

/// The newtype `orionrs_mongo::date` wraps its ISO string in for a human readable serializer:
/// transparent for JSON, a date for echoes.
pub(crate) const DATE_NEWTYPE: &str = "$__orionrs_date";

type Result<T> = std::result::Result<T, bson::ser::Error>;

/// `bson::to_bson(value)`, with the dates of `orionrs_mongo::date` as dates.
pub(crate) fn to_js_bson<T: Serialize + ?Sized>(value: &T) -> Result<Bson> {
    value.serialize(JsBson)
}

/// The date of an `orionrs_mongo::date` newtype, from its ISO string.
pub(crate) fn newtype_date<T: Serialize + ?Sized>(value: &T) -> Result<Bson> {
    let iso = bson::to_bson(value)?;
    let millis = iso.as_str().and_then(parse_iso_string);
    let millis = millis.ok_or_else(|| <bson::ser::Error as ser::Error>::custom(format!("expected an ISO date, found {iso}")))?;
    Ok(Bson::DateTime(bson::DateTime::from_millis(millis)))
}

/// What `bson` makes of a finished document: Extended JSON (`{"$date": ...}`, `{"$oid": ...}`)
/// becomes the value it describes.
fn finish_document(document: Document) -> Result<Bson> {
    if document.keys().next().is_some_and(|key| key.starts_with('$')) {
        return bson::to_bson(&document);
    }
    Ok(Bson::Document(document))
}

/// `{variant: value}`, how `bson` writes an enum variant with data.
fn in_variant(variant: Option<&'static str>, value: Bson) -> Bson {
    match variant {
        Some(variant) => Bson::Document(Document::from_iter([(variant.to_string(), value)])),
        None => value,
    }
}

struct JsBson;

/// Scalars, as `bson` writes them.
macro_rules! forward_to_bson {
    ($($method:ident($type:ty);)*) => {$(
        fn $method(self, value: $type) -> Result<Bson> {
            ser::Serializer::$method(bson::Serializer::new(), value)
        }
    )*};
}

impl ser::Serializer for JsBson {
    type Ok = Bson;
    type Error = bson::ser::Error;
    type SerializeSeq = Items;
    type SerializeTuple = Items;
    type SerializeTupleStruct = Items;
    type SerializeTupleVariant = Items;
    type SerializeMap = Fields;
    type SerializeStruct = Fields;
    type SerializeStructVariant = Fields;

    fn is_human_readable(&self) -> bool {
        true
    }

    forward_to_bson! {
        serialize_bool(bool);
        serialize_i8(i8);
        serialize_i16(i16);
        serialize_i32(i32);
        serialize_i64(i64);
        serialize_u8(u8);
        serialize_u16(u16);
        serialize_u32(u32);
        serialize_u64(u64);
        serialize_f32(f32);
        serialize_f64(f64);
        serialize_char(char);
        serialize_str(&str);
        serialize_bytes(&[u8]);
    }

    fn serialize_none(self) -> Result<Bson> {
        Ok(Bson::Null)
    }

    fn serialize_some<T: Serialize + ?Sized>(self, value: &T) -> Result<Bson> {
        value.serialize(self)
    }

    fn serialize_unit(self) -> Result<Bson> {
        Ok(Bson::Null)
    }

    fn serialize_unit_struct(self, _name: &'static str) -> Result<Bson> {
        Ok(Bson::Null)
    }

    fn serialize_unit_variant(self, _name: &'static str, _index: u32, variant: &'static str) -> Result<Bson> {
        Ok(Bson::String(variant.to_string()))
    }

    fn serialize_newtype_struct<T: Serialize + ?Sized>(self, name: &'static str, value: &T) -> Result<Bson> {
        if name == DATE_NEWTYPE {
            return newtype_date(value);
        }
        // `bson`'s own newtypes (a `bson::Uuid`, raw documents), which it turns into its types.
        if name.starts_with("$__") {
            return ser::Serializer::serialize_newtype_struct(bson::Serializer::new(), name, value);
        }
        value.serialize(self)
    }

    fn serialize_newtype_variant<T: Serialize + ?Sized>(
        self,
        _name: &'static str,
        _index: u32,
        variant: &'static str,
        value: &T,
    ) -> Result<Bson> {
        Ok(in_variant(Some(variant), value.serialize(self)?))
    }

    fn serialize_seq(self, len: Option<usize>) -> Result<Items> {
        Ok(Items { items: Vec::with_capacity(len.unwrap_or(0)), variant: None })
    }

    fn serialize_tuple(self, len: usize) -> Result<Items> {
        self.serialize_seq(Some(len))
    }

    fn serialize_tuple_struct(self, _name: &'static str, len: usize) -> Result<Items> {
        self.serialize_seq(Some(len))
    }

    fn serialize_tuple_variant(self, _name: &'static str, _index: u32, variant: &'static str, len: usize) -> Result<Items> {
        Ok(Items { items: Vec::with_capacity(len), variant: Some(variant) })
    }

    fn serialize_map(self, _len: Option<usize>) -> Result<Fields> {
        Ok(Fields { document: Document::new(), key: None, variant: None })
    }

    fn serialize_struct(self, _name: &'static str, _len: usize) -> Result<Fields> {
        self.serialize_map(None)
    }

    fn serialize_struct_variant(
        self,
        _name: &'static str,
        _index: u32,
        variant: &'static str,
        _len: usize,
    ) -> Result<Fields> {
        Ok(Fields { document: Document::new(), key: None, variant: Some(variant) })
    }
}

/// An array, or the array of a tuple variant.
struct Items {
    items: Vec<Bson>,
    variant: Option<&'static str>,
}

impl Items {
    fn push<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<()> {
        self.items.push(value.serialize(JsBson)?);
        Ok(())
    }

    fn finish(self) -> Bson {
        in_variant(self.variant, Bson::Array(self.items))
    }
}

impl ser::SerializeSeq for Items {
    type Ok = Bson;
    type Error = bson::ser::Error;

    fn serialize_element<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<()> {
        self.push(value)
    }

    fn end(self) -> Result<Bson> {
        Ok(self.finish())
    }
}

impl ser::SerializeTuple for Items {
    type Ok = Bson;
    type Error = bson::ser::Error;

    fn serialize_element<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<()> {
        self.push(value)
    }

    fn end(self) -> Result<Bson> {
        Ok(self.finish())
    }
}

impl ser::SerializeTupleStruct for Items {
    type Ok = Bson;
    type Error = bson::ser::Error;

    fn serialize_field<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<()> {
        self.push(value)
    }

    fn end(self) -> Result<Bson> {
        Ok(self.finish())
    }
}

impl ser::SerializeTupleVariant for Items {
    type Ok = Bson;
    type Error = bson::ser::Error;

    fn serialize_field<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<()> {
        self.push(value)
    }

    fn end(self) -> Result<Bson> {
        Ok(self.finish())
    }
}

/// A map, a struct, or the struct of a struct variant.
struct Fields {
    document: Document,
    key: Option<String>,
    variant: Option<&'static str>,
}

impl Fields {
    fn insert<T: Serialize + ?Sized>(&mut self, key: String, value: &T) -> Result<()> {
        self.document.insert(key, value.serialize(JsBson)?);
        Ok(())
    }

    fn finish(self) -> Result<Bson> {
        Ok(in_variant(self.variant, finish_document(self.document)?))
    }
}

impl ser::SerializeMap for Fields {
    type Ok = Bson;
    type Error = bson::ser::Error;

    fn serialize_key<T: Serialize + ?Sized>(&mut self, key: &T) -> Result<()> {
        match bson::to_bson(key)? {
            Bson::String(key) => self.key = Some(key),
            other => return Err(bson::ser::Error::InvalidDocumentKey(other)),
        }
        Ok(())
    }

    fn serialize_value<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<()> {
        let key = self.key.take().unwrap_or_default();
        self.insert(key, value)
    }

    fn end(self) -> Result<Bson> {
        self.finish()
    }
}

impl ser::SerializeStruct for Fields {
    type Ok = Bson;
    type Error = bson::ser::Error;

    fn serialize_field<T: Serialize + ?Sized>(&mut self, key: &'static str, value: &T) -> Result<()> {
        self.insert(key.to_string(), value)
    }

    fn end(self) -> Result<Bson> {
        self.finish()
    }
}

impl ser::SerializeStructVariant for Fields {
    type Ok = Bson;
    type Error = bson::ser::Error;

    fn serialize_field<T: Serialize + ?Sized>(&mut self, key: &'static str, value: &T) -> Result<()> {
        self.insert(key.to_string(), value)
    }

    fn end(self) -> Result<Bson> {
        self.finish()
    }
}
