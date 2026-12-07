//! Schemas as data, like the JS objects of `@orion-js/schema`: a [`Schema`] has [`Field`]s, and
//! each field has a [`FieldType`] and the options of a JS `SchemaNode`.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use bson::Bson;
use orionrs_core::{Result, ValidationCode};

use crate::field::Field;

type BoxFuture<T> = Pin<Box<dyn Future<Output = T> + Send>>;
pub(crate) type CleanFn = Arc<dyn Fn(Option<Bson>, Info) -> BoxFuture<Result<Option<Bson>>> + Send + Sync>;
pub(crate) type ValidateFn = Arc<dyn Fn(Option<Bson>, Info) -> BoxFuture<Result<Option<ValidationCode>>> + Send + Sync>;
pub(crate) type DefaultFn = Arc<dyn Fn(Info) -> BoxFuture<Result<Option<Bson>>> + Send + Sync>;
pub(crate) type SkipFn = Arc<dyn Fn(Bson, Info) -> BoxFuture<Result<bool>> + Send + Sync>;

/// What custom functions receive besides the value, like the JS `info`.
#[derive(Debug, Clone)]
pub struct Info {
    /// The value passed to `clean` or `validate`.
    pub doc: Arc<Bson>,
    /// The object (or array) the value is in. When cleaning, as it was before cleaning it.
    pub current_doc: Bson,
    /// The path of the value: `["items", "0", "name"]`.
    pub keys: Vec<String>,
}

/// The type of a field: JS `type`.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum FieldType {
    /// `String`: converts other values with `String(value)` and trims.
    String,
    /// `Number`: converts strings with `Number(value)`.
    Number,
    /// `'integer'`: a number without decimals. It doesn't convert strings.
    Integer,
    /// `Boolean`: converts `'true'`, `'false'` and numbers.
    Boolean,
    /// `Date`: converts ISO strings and timestamps.
    Date,
    /// `'ID'`: a string or an integer, stored as a string.
    Id,
    /// `'email'`: lowercased (not trimmed) and checked against the JS regex.
    Email,
    /// `'blackbox'`: any object, kept as it is.
    Blackbox,
    /// `'any'`: any value, kept as it is.
    Any,
    /// `createEnum(name, values)`: one of these strings.
    Enum(Arc<[String]>),
    /// `[type]`: an array of `type`.
    Array(Box<FieldType>),
    /// A nested schema.
    Schema(Schema),
    /// `fieldType({name, clean, validate})`.
    Custom(CustomType),
}

impl FieldType {
    pub fn array(item: impl Into<FieldType>) -> Self {
        Self::Array(Box::new(item.into()))
    }

    pub fn enumeration<S: Into<String>>(values: impl IntoIterator<Item = S>) -> Self {
        Self::Enum(values.into_iter().map(Into::into).collect())
    }
}

impl From<Schema> for FieldType {
    fn from(schema: Schema) -> Self {
        Self::Schema(schema)
    }
}

impl From<CustomType> for FieldType {
    fn from(custom: CustomType) -> Self {
        Self::Custom(custom)
    }
}

/// A field type of your own, like `fieldType({name, clean, validate})` in JS. Its clean runs
/// like the clean of a built-in type: on values that are not `null` or `undefined`, and again
/// after the field's default and clean.
#[derive(Clone)]
pub struct CustomType {
    pub(crate) name: String,
    pub(crate) clean: Option<CleanFn>,
    pub(crate) validate: Option<ValidateFn>,
}

impl CustomType {
    pub fn new(name: impl Into<String>) -> Self {
        Self { name: name.into(), clean: None, validate: None }
    }

    pub fn clean<F, Fut>(mut self, clean: F) -> Self
    where
        F: Fn(Option<Bson>, Info) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<Option<Bson>>> + Send + 'static,
    {
        self.clean = Some(Arc::new(move |value, info| Box::pin(clean(value, info))));
        self
    }

    pub fn validate<F, Fut>(mut self, validate: F) -> Self
    where
        F: Fn(Option<Bson>, Info) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<Option<ValidationCode>>> + Send + 'static,
    {
        self.validate = Some(Arc::new(move |value, info| Box::pin(validate(value, info))));
        self
    }
}

impl std::fmt::Debug for CustomType {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("CustomType").field("name", &self.name).finish_non_exhaustive()
    }
}

#[derive(Clone, Default)]
pub(crate) struct SchemaFields {
    /// In the order of `Object.keys` of the JS schema.
    pub(crate) fields: Vec<(String, Field)>,
    pub(crate) clean: Option<CleanFn>,
    pub(crate) validate: Option<ValidateFn>,
    pub(crate) skip_child_validation: Option<SkipFn>,
}

/// An object schema. Cheap to clone: nest it in other schemas as a field type.
///
/// ```
/// use orionrs_schema::{Field, FieldType, Schema};
///
/// let address = Schema::new().field("street", Field::string()).field("number", Field::integer().optional());
/// let user = Schema::new()
///     .field("name", Field::string().label("Name"))
///     .field("tags", Field::array(FieldType::String).default_value(Vec::<String>::new()))
///     .field("address", Field::schema(address).optional());
/// ```
#[derive(Clone, Default)]
pub struct Schema(pub(crate) Arc<SchemaFields>);

impl Schema {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a field. Like the keys of a JS object, a key that is already there is replaced in
    /// its place, and array-index keys (`"0"`) go first.
    pub fn field(mut self, key: impl Into<String>, field: impl Into<Field>) -> Self {
        let fields = &mut Arc::make_mut(&mut self.0).fields;
        crate::js::assign(fields, key.into(), field.into());
        crate::js::sort_keys(fields);
        self
    }

    /// `__clean`: changes the object after its fields are cleaned. The object's filter runs
    /// again on what it returns.
    pub fn clean_object<F, Fut>(mut self, clean: F) -> Self
    where
        F: Fn(Option<Bson>, Info) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<Option<Bson>>> + Send + 'static,
    {
        Arc::make_mut(&mut self.0).clean = Some(Arc::new(move |value, info| Box::pin(clean(value, info))));
        self
    }

    /// `__validate`: checks the object after the field's own validation, even when it is
    /// missing and optional.
    pub fn validate_object<F, Fut>(mut self, validate: F) -> Self
    where
        F: Fn(Option<Bson>, Info) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<Option<ValidationCode>>> + Send + 'static,
    {
        Arc::make_mut(&mut self.0).validate = Some(Arc::new(move |value, info| Box::pin(validate(value, info))));
        self
    }

    /// `__skipChildValidation`: when it returns `true`, the fields of the object aren't
    /// validated.
    pub fn skip_child_validation<F, Fut>(mut self, skip: F) -> Self
    where
        F: Fn(Bson, Info) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<bool>> + Send + 'static,
    {
        Arc::make_mut(&mut self.0).skip_child_validation = Some(Arc::new(move |value, info| Box::pin(skip(value, info))));
        self
    }

    pub(crate) fn fields(&self) -> &[(String, Field)] {
        &self.0.fields
    }

    pub(crate) fn has_key(&self, key: &str) -> bool {
        self.0.fields.iter().any(|(field_key, _)| field_key == key)
    }

    /// `getFieldLabels`: the labels by dotted key, of nested schemas and arrays of schemas too
    /// (`friends.name`, without the index, like JS).
    pub(crate) fn labels(&self, prefix: &str, labels: &mut Vec<(String, String)>) {
        for (key, field) in self.fields() {
            let key = if prefix.is_empty() { key.clone() } else { format!("{prefix}.{key}") };
            if let Some(label) = field.label.as_ref().filter(|label| !label.is_empty()) {
                labels.push((key.clone(), label.clone()));
            }
            let nested = match &field.kind {
                FieldType::Array(item) => item.as_ref(),
                field_type => field_type,
            };
            if let FieldType::Schema(schema) = nested {
                schema.labels(&key, labels);
            }
        }
    }
}

impl std::fmt::Debug for Schema {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_map().entries(self.0.fields.iter().map(|(key, field)| (key, field))).finish()
    }
}
