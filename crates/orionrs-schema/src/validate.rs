//! `getValidationErrors`, like `doValidation`, `getError` and `getValidationErrorsObject` of
//! `@orion-js/schema`.

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, OnceLock};

use bson::Bson;
use orionrs_core::{Result, ValidationCode};
use serde_json::Value;

use crate::field::Field;
use crate::js;
use crate::schema::{FieldType, Info};
use crate::types::{self, ValidateOptions, codes};

type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// The errors of `value` (`Bson::Undefined` is `undefined`) as a value of `field_type`, by dotted
/// key in the order JS reports them. Empty when it is valid.
pub(crate) async fn validation_errors(field_type: &FieldType, value: &Bson, options: ValidateOptions) -> Result<Vec<(String, ValidationCode)>> {
    let mut validator = Validator { options, doc: value, shared_doc: OnceLock::new(), errors: Vec::new() };
    let value = (!matches!(value, Bson::Undefined)).then_some(value);
    validator.validate(field_type, None, value, validator.doc, Vec::new()).await?;
    Ok(errors_object(validator.errors))
}

struct Validator<'a> {
    options: ValidateOptions,
    doc: &'a Bson,
    shared_doc: OnceLock<Arc<Bson>>,
    errors: Vec<(String, ValidationCode)>,
}

impl<'a> Validator<'a> {
    fn info(&self, current_doc: &Bson, keys: &[String]) -> Info {
        let doc = self.shared_doc.get_or_init(|| Arc::new(self.doc.clone())).clone();
        Info { doc, current_doc: current_doc.clone(), keys: keys.to_vec() }
    }

    /// `addError`: `errors[keys.join('.')] = code`.
    fn add_error(&mut self, keys: &[String], code: ValidationCode) {
        js::assign(&mut self.errors, keys.join("."), code);
    }

    /// `doValidation`: the node's error, or else the fields of an object or the items of an
    /// array, then the keys of the object that aren't in the schema.
    fn validate<'b>(&'b mut self, field_type: &'b FieldType, field: Option<&'b Field>, value: Option<&'a Bson>, current_doc: &'a Bson, keys: Vec<String>) -> BoxFuture<'b, Result<()>> {
        Box::pin(async move {
            if let Some(code) = self.node_error(field_type, field, value, current_doc, &keys).await? {
                self.add_error(&keys, code);
                return Ok(());
            }
            let Some(value) = value.filter(|value| !js::is_nil(Some(value))) else {
                return Ok(());
            };
            match (field_type, value) {
                (FieldType::Schema(schema), Bson::Document(document)) => {
                    if let Some(skip) = &schema.0.skip_child_validation
                        && skip(value.clone(), self.info(current_doc, &keys)).await?
                    {
                        return Ok(());
                    }
                    for (key, field) in schema.fields() {
                        let field_value = document.get(key).filter(|value| !matches!(value, Bson::Undefined));
                        let field_keys = [keys.as_slice(), std::slice::from_ref(key)].concat();
                        self.validate(&field.kind, Some(field), field_value, value, field_keys).await?;
                    }
                    for key in js::keys(document).into_iter().filter(|key| !schema.has_key(key)) {
                        let key_keys = [keys.as_slice(), &[key.to_owned()]].concat();
                        self.add_error(&key_keys, codes::NOT_IN_SCHEMA.into());
                    }
                }
                (FieldType::Array(item_type), Bson::Array(items)) => {
                    for (index, item) in items.iter().enumerate() {
                        let item = (!matches!(item, Bson::Undefined)).then_some(item);
                        let item_keys = [keys.as_slice(), &[index.to_string()]].concat();
                        self.validate(item_type, None, item, value, item_keys).await?;
                    }
                }
                _ => {}
            }
            Ok(())
        })
    }

    /// `getError`: `required`, the type's error, the field's `validate` and the schema's
    /// `__validate`. Falsy codes (`''`) are no error, like in JS.
    async fn node_error(&self, field_type: &FieldType, field: Option<&Field>, value: Option<&Bson>, current_doc: &Bson, keys: &[String]) -> Result<Option<ValidationCode>> {
        let info = || self.info(current_doc, keys);
        match value.filter(|value| !js::is_nil(Some(value))) {
            None if !field.is_some_and(|field| field.optional) && !self.options.omit_required => return Ok(Some(codes::REQUIRED.into())),
            None => {}
            Some(value) => {
                if let Some(code) = truthy(types::validate(field_type, field, value, info).await?) {
                    return Ok(Some(code));
                }
            }
        }
        if let Some(validate) = field.and_then(|field| field.validate.as_ref())
            && let Some(code) = truthy(validate(value.cloned(), info()).await?)
        {
            return Ok(Some(code));
        }
        if let FieldType::Schema(schema) = field_type
            && let Some(validate) = &schema.0.validate
        {
            return Ok(truthy(validate(value.cloned(), info()).await?));
        }
        Ok(None)
    }
}

fn truthy(code: Option<ValidationCode>) -> Option<ValidationCode> {
    code.filter(|code| !js::is_falsy_json(code.value()))
}

/// `getValidationErrorsObject`: the errors as a JS object (array-index keys first), with the
/// objects and arrays validators return flattened into dotted keys like `dot-object` does.
fn errors_object(mut errors: Vec<(String, ValidationCode)>) -> Vec<(String, ValidationCode)> {
    js::sort_keys(&mut errors);
    let mut flat = Vec::new();
    for (key, code) in errors {
        match code.value() {
            Value::Object(_) | Value::Array(_) if !is_empty(code.value()) => flatten(&key, code.value(), &mut flat),
            _ => js::assign(&mut flat, key, code),
        }
    }
    js::sort_keys(&mut flat);
    flat
}

fn is_empty(value: &Value) -> bool {
    match value {
        Value::Object(object) => object.is_empty(),
        Value::Array(items) => items.is_empty(),
        _ => false,
    }
}

fn flatten(path: &str, value: &Value, flat: &mut Vec<(String, ValidationCode)>) {
    let children: Vec<(String, &Value)> = match value {
        Value::Object(object) => {
            let mut entries: Vec<(String, &Value)> = object.iter().map(|(key, value)| (key.clone(), value)).collect();
            js::sort_keys(&mut entries);
            entries
        }
        Value::Array(items) => items.iter().enumerate().map(|(index, value)| (index.to_string(), value)).collect(),
        _ => Vec::new(),
    };
    for (key, child) in children {
        let child_path = format!("{path}.{key}");
        match child {
            Value::Object(_) | Value::Array(_) if !is_empty(child) => flatten(&child_path, child, flat),
            _ => js::assign(flat, child_path, ValidationCode::with_value(js::json_to_string(child), child.clone())),
        }
    }
}
