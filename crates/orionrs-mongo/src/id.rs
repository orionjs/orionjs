//! Typed ids: an `Id<Example>` can't be passed where an `Id<User>` is expected.

use std::borrow::Borrow;
use std::cmp::Ordering;
use std::convert::Infallible;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::marker::PhantomData;

use mongodb::bson::Bson;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// The prefix of a model's ids, the one passed to `typedId(prefix)` in JS.
pub trait IdPrefix {
    const PREFIX: &'static str;
}

/// The id of a `T`. A string in MongoDB and JSON, like the ids of `typedId` in JS.
///
/// ```
/// use orionrs_mongo::{Id, IdPrefix};
///
/// #[derive(serde::Serialize, serde::Deserialize)]
/// struct Example {
///     #[serde(rename = "_id")]
///     id: Id<Example>,
///     name: String,
/// }
///
/// impl IdPrefix for Example {
///     const PREFIX: &'static str = "ex";
/// }
///
/// let example = Example { id: Id::new(), name: "hi".into() };
/// assert!(example.id.as_str().starts_with("ex-"));
/// ```
///
/// Reading an id (from MongoDB, JSON or a path) doesn't check its prefix: ids written before
/// a model had one stay readable.
pub struct Id<T> {
    value: String,
    model: PhantomData<fn() -> T>,
}

impl<T: IdPrefix> Id<T> {
    /// A new `{prefix}-{uuidv7}` id.
    #[expect(clippy::new_without_default, reason = "a Default that generates a new id would surprise")]
    pub fn new() -> Self {
        Self::from_string(crate::typed_id(T::PREFIX))
    }
}

impl<T> Id<T> {
    /// An existing id of a `T`.
    pub fn from_string(value: impl Into<String>) -> Self {
        Self { value: value.into(), model: PhantomData }
    }

    pub fn as_str(&self) -> &str {
        &self.value
    }

    pub fn into_string(self) -> String {
        self.value
    }
}

impl<T> Clone for Id<T> {
    fn clone(&self) -> Self {
        Self::from_string(self.value.clone())
    }
}

impl<T> PartialEq for Id<T> {
    fn eq(&self, other: &Self) -> bool {
        self.value == other.value
    }
}

impl<T> Eq for Id<T> {}

impl<T> PartialOrd for Id<T> {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl<T> Ord for Id<T> {
    fn cmp(&self, other: &Self) -> Ordering {
        self.value.cmp(&other.value)
    }
}

impl<T> Hash for Id<T> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.value.hash(state);
    }
}

impl<T> fmt::Debug for Id<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.value, formatter)
    }
}

impl<T> fmt::Display for Id<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.value)
    }
}

impl<T> AsRef<str> for Id<T> {
    fn as_ref(&self) -> &str {
        &self.value
    }
}

/// Ids compare and hash like their string, so maps keyed by `Id<T>` can be read with a `&str`.
impl<T> Borrow<str> for Id<T> {
    fn borrow(&self) -> &str {
        &self.value
    }
}

/// Like [`Id::from_string`]: parsing doesn't check the prefix either.
impl<T> std::str::FromStr for Id<T> {
    type Err = Infallible;

    fn from_str(value: &str) -> Result<Self, Infallible> {
        Ok(Self::from_string(value))
    }
}

impl<T> Serialize for Id<T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.value.serialize(serializer)
    }
}

impl<'de, T> Deserialize<'de> for Id<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer).map(Self::from_string)
    }
}

/// So ids go straight into `doc!` filters: `doc! {"_id": &id}`.
impl<T> From<Id<T>> for Bson {
    fn from(id: Id<T>) -> Self {
        Bson::String(id.value)
    }
}

#[cfg(test)]
mod tests {
    use mongodb::bson::{self, doc};

    use super::*;

    struct Example;

    impl IdPrefix for Example {
        const PREFIX: &'static str = "ex";
    }

    #[test]
    fn is_a_string_with_the_prefix_of_its_model() {
        let id = Id::<Example>::new();
        assert!(id.as_str().starts_with("ex-"));
        assert_eq!(bson::to_bson(&id).unwrap(), Bson::String(id.to_string()));
        assert_eq!(doc! {"_id": &id}.get_str("_id").unwrap(), id.as_str());
        assert_eq!(serde_json::from_str::<Id<Example>>(&format!("\"{id}\"")).unwrap(), id);
        assert_eq!(id.as_str().parse::<Id<Example>>().unwrap(), id);
        assert!(std::collections::HashSet::from([id.clone()]).contains(id.as_str()));
    }
}
