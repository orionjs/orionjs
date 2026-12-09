//! Decoding values that came from JS, which can hold `undefined`.

use std::any::Any;

use orionrs_pulse::bson::{self, Bson, Document, document};
use serde::de::{self, DeserializeOwned, DeserializeSeed, Deserializer, IntoDeserializer, MapAccess, SeqAccess, Unexpected, Visitor};

/// What the visitor of `Bson` and `Document` expects.
const BSON_EXPECTING: &str = "a Bson";

/// Decodes a value that came from JS. `undefined` stays `Bson::Undefined` where the type is a
/// `Bson` or a `Document` (a handler that reads raw params tells it apart from `null`, like in
/// JS), and is `null` for everything else: `None`, or `Value::Null`. If that doesn't decode (a
/// `#[serde(default)]` field that isn't an `Option`), `undefined` properties are left out.
///
/// The [`crate::Requester`] decodes answers with it; use it to type a value you also keep raw:
///
/// ```
/// use orionrs_echoes::orionrs_pulse::bson::{Bson, doc};
///
/// #[derive(serde::Deserialize)]
/// struct Website {
///     domains: Option<Vec<String>>,
/// }
///
/// let raw = Bson::Document(doc! {"domains": Bson::Undefined});
/// let website: Website = orionrs_echoes::js::from_js_bson(raw).unwrap();
/// assert!(website.domains.is_none());
/// ```
///
/// A `Bson` or a `Document` is the value itself, neither copied nor rebuilt.
pub fn from_js_bson<T: DeserializeOwned + 'static>(value: Bson) -> Result<T, bson::de::Error> {
    let value = match itself::<T>(value) {
        Ok(itself) => return Ok(itself),
        Err(value) => value,
    };
    if !has_undefined(&value) {
        return bson::from_bson(value);
    }
    // Read by reference: the value is only consumed if the second try needs it.
    match T::deserialize(JsValue(&value)) {
        Ok(decoded) => Ok(decoded),
        Err(error) => bson::from_bson(remove_undefined(value)).map_err(|_| error),
    }
}

/// `value` when `T` is `Bson`, or `Document` and `value` is one.
fn itself<T: 'static>(value: Bson) -> Result<T, Bson> {
    let mut bson = Some(value);
    if let Some(itself) = take_as::<T, _>(&mut bson) {
        return Ok(itself);
    }
    match bson {
        Some(Bson::Document(document)) => {
            let mut document = Some(document);
            if let Some(itself) = take_as::<T, Document>(&mut document) {
                return Ok(itself);
            }
            Err(Bson::Document(document.unwrap_or_default()))
        }
        bson => Err(bson.unwrap_or(Bson::Null)),
    }
}

/// The value in `slot` if its type is `T`.
fn take_as<T: 'static, U: 'static>(slot: &mut Option<U>) -> Option<T> {
    (slot as &mut dyn Any).downcast_mut::<Option<T>>().and_then(Option::take)
}

fn has_undefined(value: &Bson) -> bool {
    match value {
        Bson::Undefined => true,
        Bson::Document(document) => document.values().any(has_undefined),
        Bson::Array(items) => items.iter().any(has_undefined),
        _ => false,
    }
}

/// `value` without its `undefined` properties. In arrays they are `null`.
fn remove_undefined(value: Bson) -> Bson {
    match value {
        Bson::Undefined => Bson::Null,
        Bson::Document(document) => Bson::Document(
            document
                .into_iter()
                .filter(|(_, value)| *value != Bson::Undefined)
                .map(|(key, value)| (key, remove_undefined(value)))
                .collect(),
        ),
        Bson::Array(items) => Bson::Array(items.into_iter().map(remove_undefined).collect()),
        value => value,
    }
}

fn expects_bson<'de, V: Visitor<'de>>(visitor: &V) -> bool {
    struct Expecting<'a, V>(&'a V);

    impl<'de, V: Visitor<'de>> std::fmt::Display for Expecting<'_, V> {
        fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            self.0.expecting(formatter)
        }
    }

    Expecting(visitor).to_string() == BSON_EXPECTING
}

/// A value from JS: the BSON deserializer, but `undefined` is `null` unless the type is a `Bson`
/// or a `Document`, and in objects and arrays too.
struct JsValue<'a>(&'a Bson);

impl JsValue<'_> {
    /// The BSON deserializer of the value, a copy of it (a scalar, mostly).
    fn defined<'de, V: Visitor<'de>>(self, visitor: &V) -> Result<bson::Deserializer, bson::de::Error> {
        if *self.0 == Bson::Undefined {
            return Err(de::Error::invalid_type(Unexpected::Other("undefined"), visitor));
        }
        Ok(bson::Deserializer::new(self.0.clone()))
    }
}

macro_rules! forward_to_bson {
    ($($method:ident($($argument:ident: $type:ty),*);)*) => {$(
        fn $method<V: Visitor<'de>>(self, $($argument: $type,)* visitor: V) -> Result<V::Value, Self::Error> {
            self.defined(&visitor)?.$method($($argument,)* visitor)
        }
    )*};
}

impl<'de> Deserializer<'de> for JsValue<'_> {
    type Error = bson::de::Error;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        match self.0 {
            Bson::Undefined if expects_bson(&visitor) => bson::Deserializer::new(Bson::Undefined).deserialize_any(visitor),
            Bson::Undefined => visitor.visit_unit(),
            Bson::Document(document) => visitor.visit_map(Properties { entries: document.iter(), value: None }),
            Bson::Array(items) => visitor.visit_seq(Items(items.iter())),
            value => bson::Deserializer::new(value.clone()).deserialize_any(visitor),
        }
    }

    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        match self.0 {
            Bson::Null | Bson::Undefined => visitor.visit_none(),
            value => visitor.visit_some(JsValue(value)),
        }
    }

    fn deserialize_unit<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        match self.0 {
            Bson::Undefined => visitor.visit_unit(),
            value => bson::Deserializer::new(value.clone()).deserialize_unit(visitor),
        }
    }

    fn deserialize_ignored_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        visitor.visit_unit()
    }

    /// The BSON deserializer's own newtypes (raw documents, UUIDs) read the value as it is.
    fn deserialize_newtype_struct<V: Visitor<'de>>(self, name: &'static str, visitor: V) -> Result<V::Value, Self::Error> {
        if name.starts_with("$__") {
            return bson::Deserializer::new(self.0.clone()).deserialize_newtype_struct(name, visitor);
        }
        visitor.visit_newtype_struct(self)
    }

    fn deserialize_map<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        match self.0 {
            Bson::Document(document) => visitor.visit_map(Properties { entries: document.iter(), value: None }),
            value => JsValue(value).defined(&visitor)?.deserialize_map(visitor),
        }
    }

    fn deserialize_struct<V: Visitor<'de>>(
        self,
        name: &'static str,
        fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Self::Error> {
        match self.0 {
            Bson::Document(document) => visitor.visit_map(Properties { entries: document.iter(), value: None }),
            value => JsValue(value).defined(&visitor)?.deserialize_struct(name, fields, visitor),
        }
    }

    fn deserialize_seq<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        match self.0 {
            Bson::Array(items) => visitor.visit_seq(Items(items.iter())),
            value => JsValue(value).defined(&visitor)?.deserialize_seq(visitor),
        }
    }

    fn deserialize_tuple<V: Visitor<'de>>(self, len: usize, visitor: V) -> Result<V::Value, Self::Error> {
        match self.0 {
            Bson::Array(items) => visitor.visit_seq(Items(items.iter())),
            value => JsValue(value).defined(&visitor)?.deserialize_tuple(len, visitor),
        }
    }

    fn deserialize_tuple_struct<V: Visitor<'de>>(self, name: &'static str, len: usize, visitor: V) -> Result<V::Value, Self::Error> {
        match self.0 {
            Bson::Array(items) => visitor.visit_seq(Items(items.iter())),
            value => JsValue(value).defined(&visitor)?.deserialize_tuple_struct(name, len, visitor),
        }
    }

    fn is_human_readable(&self) -> bool {
        bson::Deserializer::new(Bson::Null).is_human_readable()
    }

    forward_to_bson! {
        deserialize_bool();
        deserialize_i8();
        deserialize_i16();
        deserialize_i32();
        deserialize_i64();
        deserialize_u8();
        deserialize_u16();
        deserialize_u32();
        deserialize_u64();
        deserialize_f32();
        deserialize_f64();
        deserialize_char();
        deserialize_str();
        deserialize_string();
        deserialize_bytes();
        deserialize_byte_buf();
        deserialize_identifier();
        deserialize_unit_struct(name: &'static str);
        deserialize_enum(name: &'static str, variants: &'static [&'static str]);
    }
}

struct Properties<'a> {
    entries: document::Iter<'a>,
    value: Option<&'a Bson>,
}

impl<'de> MapAccess<'de> for Properties<'_> {
    type Error = bson::de::Error;

    fn next_key_seed<K: DeserializeSeed<'de>>(&mut self, seed: K) -> Result<Option<K::Value>, Self::Error> {
        let Some((key, value)) = self.entries.next() else { return Ok(None) };
        self.value = Some(value);
        seed.deserialize(IntoDeserializer::<Self::Error>::into_deserializer(key.as_str())).map(Some)
    }

    fn next_value_seed<V: DeserializeSeed<'de>>(&mut self, seed: V) -> Result<V::Value, Self::Error> {
        let value = self.value.take().ok_or_else(|| <bson::de::Error as de::Error>::custom("a value without a key"))?;
        seed.deserialize(JsValue(value))
    }

    fn size_hint(&self) -> Option<usize> {
        self.entries.size_hint().1
    }
}

struct Items<'a>(std::slice::Iter<'a, Bson>);

impl<'de> SeqAccess<'de> for Items<'_> {
    type Error = bson::de::Error;

    fn next_element_seed<T: DeserializeSeed<'de>>(&mut self, seed: T) -> Result<Option<T::Value>, Self::Error> {
        self.0.next().map(|item| seed.deserialize(JsValue(item))).transpose()
    }

    fn size_hint(&self) -> Option<usize> {
        Some(self.0.len())
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use orionrs_pulse::bson::{Bson, Document, doc};
    use serde::Deserialize;
    use serde_json::json;

    use super::from_js_bson;

    #[derive(Deserialize, Debug, PartialEq)]
    struct Raw(Document);

    #[derive(Deserialize, Debug, PartialEq)]
    struct Typed {
        device_id: Option<String>,
        data: Option<serde_json::Value>,
        list: Vec<Option<i32>>,
        #[serde(default)]
        limit: i32,
    }

    /// `{deviceId: undefined, ...}` from JS: raw params keep `undefined`, typed ones read it as
    /// `null`.
    /// A `Bson` or a `Document` is the value itself, `undefined` included.
    #[test]
    fn returns_bson_and_documents_as_they_are() {
        let value = doc! {"a": Bson::Undefined, "b": [1, Bson::Undefined], "c": {"d": Bson::Undefined}};
        assert_eq!(from_js_bson::<Bson>(Bson::Document(value.clone())).unwrap(), Bson::Document(value.clone()));
        assert_eq!(from_js_bson::<Document>(Bson::Document(value.clone())).unwrap(), value);
        assert!(from_js_bson::<Document>(Bson::Int32(1)).is_err());
    }

    #[test]
    fn keeps_undefined_only_in_bson_values() {
        let params = Bson::Document(doc! {
            "device_id": Bson::Undefined,
            "data": {"a": Bson::Undefined, "b": 1},
            "list": [1, Bson::Undefined],
            "when": Bson::DateTime(orionrs_pulse::bson::DateTime::from_millis(0)),
        });
        let raw: Raw = from_js_bson(params.clone()).unwrap();
        assert_eq!(raw.0.get("device_id"), Some(&Bson::Undefined));
        assert_eq!(raw.0.get_document("data").unwrap().get("a"), Some(&Bson::Undefined));
        assert_eq!(raw.0.get_array("list").unwrap()[1], Bson::Undefined);
        assert_eq!(raw.0.get("when"), Some(&Bson::DateTime(orionrs_pulse::bson::DateTime::from_millis(0))));
        let bson: Bson = from_js_bson(params.clone()).unwrap();
        assert_eq!(bson, params);
        let map: HashMap<String, Bson> = from_js_bson(params.clone()).unwrap();
        assert_eq!(map["device_id"], Bson::Undefined);

        let typed: Typed = from_js_bson(params.clone()).unwrap();
        let expected = Typed { device_id: None, data: Some(json!({"a": null, "b": 1})), list: vec![Some(1), None], limit: 0 };
        assert_eq!(typed, expected);
        let json: serde_json::Value = from_js_bson(Bson::Document(doc! {"a": Bson::Undefined})).unwrap();
        assert_eq!(json, json!({"a": null}));

        let typed: Typed = from_js_bson(Bson::Document(doc! {"list": [], "limit": Bson::Undefined})).unwrap();
        assert_eq!(typed.limit, 0);
        let answer: Option<String> = from_js_bson(Bson::Undefined).unwrap();
        assert_eq!(answer, None);
        let answer: Bson = from_js_bson(Bson::Undefined).unwrap();
        assert_eq!(answer, Bson::Undefined);
        from_js_bson::<()>(Bson::Undefined).unwrap();
    }
}
