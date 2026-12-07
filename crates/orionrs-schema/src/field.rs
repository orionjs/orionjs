//! A field of a schema: a JS `SchemaNode` and its options.

use std::future::Future;
use std::sync::Arc;

use bson::Bson;
use orionrs_core::{Result, ValidationCode};

use crate::schema::{CleanFn, CustomType, DefaultFn, FieldType, Info, Schema, ValidateFn};

#[derive(Clone)]
pub(crate) enum DefaultValue {
    Value(Bson),
    Function(DefaultFn),
}

/// A field of a schema: a JS `SchemaNode` (`{type, optional, defaultValue, clean, ...}`).
#[derive(Clone)]
pub struct Field {
    pub(crate) kind: FieldType,
    pub(crate) optional: bool,
    pub(crate) min: Option<f64>,
    pub(crate) max: Option<f64>,
    pub(crate) allowed_values: Option<Vec<String>>,
    pub(crate) label: Option<String>,
    pub(crate) default_value: Option<DefaultValue>,
    pub(crate) clean: Option<CleanFn>,
    pub(crate) validate: Option<ValidateFn>,
}

impl Field {
    pub fn new(field_type: impl Into<FieldType>) -> Self {
        Self { kind: field_type.into(), optional: false, min: None, max: None, allowed_values: None, label: None, default_value: None, clean: None, validate: None }
    }

    pub fn string() -> Self {
        Self::new(FieldType::String)
    }

    pub fn number() -> Self {
        Self::new(FieldType::Number)
    }

    pub fn integer() -> Self {
        Self::new(FieldType::Integer)
    }

    pub fn boolean() -> Self {
        Self::new(FieldType::Boolean)
    }

    pub fn date() -> Self {
        Self::new(FieldType::Date)
    }

    pub fn id() -> Self {
        Self::new(FieldType::Id)
    }

    pub fn email() -> Self {
        Self::new(FieldType::Email)
    }

    pub fn blackbox() -> Self {
        Self::new(FieldType::Blackbox)
    }

    pub fn any() -> Self {
        Self::new(FieldType::Any)
    }

    pub fn enumeration<S: Into<String>>(values: impl IntoIterator<Item = S>) -> Self {
        Self::new(FieldType::enumeration(values))
    }

    pub fn array(item: impl Into<FieldType>) -> Self {
        Self::new(FieldType::array(item))
    }

    pub fn schema(schema: Schema) -> Self {
        Self::new(FieldType::Schema(schema))
    }

    /// `optional: true`: `null` and `undefined` are valid.
    pub fn optional(mut self) -> Self {
        self.optional = true;
        self
    }

    /// The minimum length of a string (in UTF-16 units, like JS) or value of a number.
    pub fn min(mut self, min: impl Into<f64>) -> Self {
        self.min = Some(min.into());
        self
    }

    /// The maximum length of a string (in UTF-16 units, like JS) or value of a number.
    pub fn max(mut self, max: impl Into<f64>) -> Self {
        self.max = Some(max.into());
        self
    }

    /// The values a string can have.
    pub fn allowed_values<S: Into<String>>(mut self, values: impl IntoIterator<Item = S>) -> Self {
        self.allowed_values = Some(values.into_iter().map(Into::into).collect());
        self
    }

    /// The label forms show, sent with the errors of the field.
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// The value of the field when it is `null` or `undefined`. A `null` default does nothing,
    /// like in JS.
    pub fn default_value(mut self, value: impl Into<Bson>) -> Self {
        self.default_value = Some(DefaultValue::Value(value.into()));
        self
    }

    /// Computes the value of the field when it is `null` or `undefined` (`defaultValue` as a
    /// function). `None` is `undefined`.
    pub fn default_with<F, Fut>(mut self, default: F) -> Self
    where
        F: Fn(Info) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<Option<Bson>>> + Send + 'static,
    {
        self.default_value = Some(DefaultValue::Function(Arc::new(move |info| Box::pin(default(info)))));
        self
    }

    /// Changes the value after the type's clean and the default; the type's clean runs again
    /// on what it returns. `None` is `undefined`: the key is removed. An error becomes
    /// `Error cleaning field <key>, error: <message>`, like in JS.
    pub fn clean<F, Fut>(mut self, clean: F) -> Self
    where
        F: Fn(Option<Bson>, Info) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<Option<Bson>>> + Send + 'static,
    {
        self.clean = Some(Arc::new(move |value, info| Box::pin(clean(value, info))));
        self
    }

    /// Checks the value after the type's validation, even when it is missing and optional.
    /// Returns the error code, or `None` when it is valid. An `Err` fails the whole validation
    /// with that error, like a JS validator that throws.
    pub fn validate<F, Fut>(mut self, validate: F) -> Self
    where
        F: Fn(Option<Bson>, Info) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<Option<ValidationCode>>> + Send + 'static,
    {
        self.validate = Some(Arc::new(move |value, info| Box::pin(validate(value, info))));
        self
    }
}

impl From<FieldType> for Field {
    fn from(field_type: FieldType) -> Self {
        Self::new(field_type)
    }
}

impl From<Schema> for Field {
    fn from(schema: Schema) -> Self {
        Self::new(schema)
    }
}

impl From<CustomType> for Field {
    fn from(custom: CustomType) -> Self {
        Self::new(custom)
    }
}

impl std::fmt::Debug for Field {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Field")
            .field("type", &self.kind)
            .field("optional", &self.optional)
            .field("min", &self.min)
            .field("max", &self.max)
            .field("allowed_values", &self.allowed_values)
            .field("label", &self.label)
            .finish_non_exhaustive()
    }
}
