//! Reading inputs like Orionjs resolvers: [`trim`] cleans strings like `@orion-js/schema`, and
//! [`Patch`] writes the fields a request sent, keeping a field sent as `null` apart from one
//! left out.

use async_graphql::MaybeUndefined;
use orionrs_mongo::bson::{Bson, DateTime, Document};
use orionrs_mongo::js_number;

use crate::{BigInt, Date};

/// A value whose strings [`trim`] trims.
pub trait Trim {
    fn trim_strings(&mut self);
}

impl Trim for String {
    fn trim_strings(&mut self) {
        let trimmed = orionrs_core::js::trim(self);
        if trimmed.len() != self.len() {
            *self = trimmed.to_string();
        }
    }
}

impl<T: Trim> Trim for Option<T> {
    fn trim_strings(&mut self) {
        if let Some(value) = self {
            value.trim_strings();
        }
    }
}

impl<T: Trim> Trim for MaybeUndefined<T> {
    fn trim_strings(&mut self) {
        if let MaybeUndefined::Value(value) = self {
            value.trim_strings();
        }
    }
}

impl<T: Trim> Trim for Vec<T> {
    fn trim_strings(&mut self) {
        self.iter_mut().for_each(Trim::trim_strings);
    }
}

/// Trims strings like JS `trim()`, as `@orion-js/schema` does before it validates (its
/// `trimStrings`). For arguments and input fields: `#[graphql(process_with = "orionrs_graphql::trim")]`
/// on a `String`, `Option`, `MaybeUndefined` or `Vec` of them.
pub fn trim<T: Trim + ?Sized>(value: &mut T) {
    value.trim_strings();
}

/// A value [`Patch::set`] writes, as the Node MongoDB driver writes the JS value: numbers are an
/// int32 when they are an integer that fits, a double otherwise (see [`js_number()`]).
pub trait ToBson {
    fn to_bson(&self) -> Bson;
}

impl ToBson for str {
    fn to_bson(&self) -> Bson {
        Bson::String(self.to_string())
    }
}

impl ToBson for String {
    fn to_bson(&self) -> Bson {
        Bson::String(self.clone())
    }
}

impl<T: ToBson + ?Sized> ToBson for &T {
    fn to_bson(&self) -> Bson {
        (**self).to_bson()
    }
}

impl ToBson for bool {
    fn to_bson(&self) -> Bson {
        Bson::Boolean(*self)
    }
}

impl ToBson for f64 {
    fn to_bson(&self) -> Bson {
        js_number(*self)
    }
}

impl ToBson for i32 {
    fn to_bson(&self) -> Bson {
        Bson::Int32(*self)
    }
}

impl ToBson for i64 {
    #[expect(clippy::cast_precision_loss, reason = "JS numbers are doubles")]
    fn to_bson(&self) -> Bson {
        js_number(*self as f64)
    }
}

impl ToBson for BigInt {
    fn to_bson(&self) -> Bson {
        self.0.to_bson()
    }
}

impl ToBson for Date {
    fn to_bson(&self) -> Bson {
        Bson::DateTime(self.0)
    }
}

impl ToBson for DateTime {
    fn to_bson(&self) -> Bson {
        Bson::DateTime(*self)
    }
}

impl ToBson for Document {
    fn to_bson(&self) -> Bson {
        Bson::Document(self.clone())
    }
}

impl ToBson for Bson {
    fn to_bson(&self) -> Bson {
        self.clone()
    }
}

/// `None` is `null`, as in a list with `null` items.
impl<T: ToBson> ToBson for Option<T> {
    fn to_bson(&self) -> Bson {
        self.as_ref().map_or(Bson::Null, ToBson::to_bson)
    }
}

impl<T: ToBson> ToBson for Vec<T> {
    fn to_bson(&self) -> Bson {
        Bson::Array(self.iter().map(ToBson::to_bson).collect())
    }
}

/// The fields a request sent, for a `$set` or a nested object: a field left out
/// (`MaybeUndefined::Undefined`) isn't written, one sent as `null` is written as `null`, like the
/// params JS resolvers get.
///
/// ```
/// use async_graphql::MaybeUndefined;
/// use orionrs_graphql::Patch;
///
/// let name = MaybeUndefined::Value(String::from("Ana"));
/// let region: MaybeUndefined<String> = MaybeUndefined::Null;
/// let lat: MaybeUndefined<f64> = MaybeUndefined::Undefined;
/// let location = MaybeUndefined::Value(-33.4);
/// let set = Patch::new()
///     .set("name", &name)
///     .set("region", &region)
///     .set_with("location", &location, |lng| Patch::new().set("lat", &lat).set("lng", &MaybeUndefined::Value(*lng)).into())
///     .into_document();
/// assert_eq!(set.to_string(), r#"{ "name": "Ana", "region": null, "location": { "lng": -33.4 } }"#);
/// ```
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Patch(Document);

impl Patch {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Writes `value` at `key` with [`ToBson`], when it was sent.
    #[must_use]
    pub fn set<T: ToBson>(self, key: &str, value: &MaybeUndefined<T>) -> Self {
        self.set_with(key, value, ToBson::to_bson)
    }

    /// Writes `value` at `key` when it was sent, and `default` when it wasn't or was `null`: a
    /// `defaultValue` of Orionjs schemas.
    #[must_use]
    pub fn set_or<T: ToBson>(mut self, key: &str, value: &MaybeUndefined<T>, default: impl ToBson) -> Self {
        let value = match value {
            MaybeUndefined::Value(value) => value.to_bson(),
            MaybeUndefined::Null | MaybeUndefined::Undefined => default.to_bson(),
        };
        self.0.insert(key, value);
        self
    }

    /// Writes `value` at `key`.
    #[must_use]
    pub fn set_value(mut self, key: &str, value: impl ToBson) -> Self {
        self.0.insert(key, value.to_bson());
        self
    }

    /// Writes `value` at `key` when it's `Some`.
    #[must_use]
    pub fn set_some(mut self, key: &str, value: Option<impl ToBson>) -> Self {
        if let Some(value) = value {
            self.0.insert(key, value.to_bson());
        }
        self
    }

    /// Writes `convert(value)` at `key`, when it was sent: for nested inputs and values that
    /// change (a wrapped longitude, an enum).
    #[must_use]
    pub fn set_with<T>(mut self, key: &str, value: &MaybeUndefined<T>, convert: impl FnOnce(&T) -> Bson) -> Self {
        match value {
            MaybeUndefined::Undefined => {}
            MaybeUndefined::Null => {
                self.0.insert(key, Bson::Null);
            }
            MaybeUndefined::Value(value) => {
                self.0.insert(key, convert(value));
            }
        }
        self
    }

    /// Whether nothing was sent.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    #[must_use]
    pub fn into_document(self) -> Document {
        self.0
    }
}

impl From<Patch> for Document {
    fn from(patch: Patch) -> Self {
        patch.0
    }
}

impl From<Patch> for Bson {
    fn from(patch: Patch) -> Self {
        Bson::Document(patch.0)
    }
}

#[cfg(test)]
mod tests {
    use async_graphql::MaybeUndefined;
    use orionrs_mongo::bson::{Bson, doc};

    use super::{BigInt, Patch, trim};

    #[test]
    fn trims_like_javascript() {
        let mut name = String::from("\u{a0} Ana \u{feff}\n");
        trim(&mut name);
        assert_eq!(name, "Ana");
        let mut list = MaybeUndefined::Value(vec![Some(String::from(" a ")), None]);
        trim(&mut list);
        assert_eq!(list, MaybeUndefined::Value(vec![Some(String::from("a")), None]));
    }

    #[test]
    fn writes_what_the_request_sent() {
        let sent = |value: f64| MaybeUndefined::Value(value);
        let patch = Patch::new()
            .set("name", &MaybeUndefined::Value(String::from("Ana")))
            .set("region", &MaybeUndefined::<String>::Null)
            .set("deviceId", &MaybeUndefined::<String>::Undefined)
            .set("weight", &sent(2.0))
            .set("priority", &sent(1.5))
            .set("count", &MaybeUndefined::Value(BigInt(3_000_000_000)))
            .set("ids", &MaybeUndefined::Value(vec![Some(String::from("a")), None]))
            .set_with("location", &sent(-430.6), |lng| Patch::new().set("lng", &MaybeUndefined::Value(lng + 360.0)).into());
        let expected = doc! {
            "name": "Ana",
            "region": Bson::Null,
            "weight": 2,
            "priority": 1.5,
            "count": 3_000_000_000.0,
            "ids": ["a", Bson::Null],
            "location": {"lng": (-430.6_f64 + 360.0)},
        };
        assert_eq!(patch.into_document(), expected);
        assert!(Patch::new().set("name", &MaybeUndefined::<String>::Undefined).is_empty());
    }

    #[test]
    fn writes_defaults_and_values() {
        let patch = Patch::new()
            .set_or("enabled", &MaybeUndefined::<bool>::Undefined, true)
            .set_or("weight", &MaybeUndefined::<f64>::Null, 1.0)
            .set_or("name", &MaybeUndefined::Value(String::from("Ana")), "none")
            .set_value("status", "active")
            .set_some("source", Some(&String::from("web")))
            .set_some("branch", None::<String>);
        let expected = doc! {"enabled": true, "weight": 1, "name": "Ana", "status": "active", "source": "web"};
        assert_eq!(patch.into_document(), expected);
    }
}
