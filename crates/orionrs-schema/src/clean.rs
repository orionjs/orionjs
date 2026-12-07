//! `clean`, like `recursiveClean` and `cleanType` of `@orion-js/schema`.

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, OnceLock};

use bson::{Bson, Document};
use orionrs_core::{Error, Result};

use crate::field::{DefaultValue, Field};
use crate::js;
use crate::schema::{FieldType, Info, Schema};
use crate::types::{self, CleanOptions};

type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Cleans `value` (`Bson::Undefined` is `undefined`) as a value of `field_type`.
pub(crate) async fn clean(field_type: &FieldType, value: Bson, options: CleanOptions) -> Result<Bson> {
    // `if (!doc) return doc`
    if js::is_falsy(&value) {
        return Ok(js::normalize(value));
    }
    let value = js::normalize(value);
    let cleaner = Cleaner { options, doc: &value, shared_doc: OnceLock::new() };
    let result = cleaner.clean(field_type, None, Some(&value), &value, Vec::new()).await?;
    Ok(result.map_or(Bson::Undefined, js::normalize))
}

struct Cleaner<'a> {
    options: CleanOptions,
    doc: &'a Bson,
    shared_doc: OnceLock<Arc<Bson>>,
}

/// `undefined` for a missing key or a `Bson::Undefined`.
fn defined(value: Option<&Bson>) -> Option<&Bson> {
    value.filter(|value| !matches!(value, Bson::Undefined))
}

impl Cleaner<'_> {
    fn info(&self, current_doc: &Bson, keys: &[String]) -> Info {
        let doc = self.shared_doc.get_or_init(|| Arc::new(self.doc.clone())).clone();
        Info { doc, current_doc: current_doc.clone(), keys: keys.to_vec() }
    }

    /// `recursiveClean`'s `clean`: the fields of an object and the items of an array first, then
    /// the node itself.
    fn clean<'b>(&'b self, field_type: &'b FieldType, field: Option<&'b Field>, value: Option<&'b Bson>, current_doc: &'b Bson, keys: Vec<String>) -> BoxFuture<'b, Result<Option<Bson>>> {
        Box::pin(async move {
            match (field_type, value) {
                (FieldType::Schema(schema), Some(object @ Bson::Document(document))) => {
                    let cleaned = self.clean_fields(schema, document, object, &keys).await?;
                    self.clean_type(field_type, field, Some(Bson::Document(cleaned)), current_doc, &keys).await
                }
                (FieldType::Array(item_type), Some(value)) if !js::is_nil(Some(value)) => {
                    let wrapped;
                    let array = match value {
                        Bson::Array(_) => value,
                        value => {
                            wrapped = Bson::Array(vec![value.clone()]);
                            &wrapped
                        }
                    };
                    let items = self.clean_items(item_type, array, &keys).await?;
                    self.clean_type(field_type, field, Some(Bson::Array(items)), current_doc, &keys).await
                }
                _ => self.clean_type(field_type, field, defined(value).cloned(), current_doc, &keys).await,
            }
        })
    }

    /// `cleanObjectFields`: the schema's keys, without the `undefined` ones. Errors say which
    /// field failed, like JS.
    async fn clean_fields(&self, schema: &Schema, document: &Document, object: &Bson, keys: &[String]) -> Result<Document> {
        let mut cleaned = Document::new();
        for (key, field) in schema.fields() {
            let field_keys = [keys, std::slice::from_ref(key)].concat();
            let value = self.clean(&field.kind, Some(field), defined(document.get(key)), object, field_keys).await;
            match value {
                Ok(Some(value)) => {
                    cleaned.insert(key.clone(), value);
                }
                Ok(None) => {}
                Err(error) => return Err(Error::internal(format!("Error cleaning field {key}, error: {}", error.message()))),
            }
        }
        Ok(cleaned)
    }

    /// `cleanArrayItems`: each item as a node of the array's item type, without the `undefined`
    /// ones.
    async fn clean_items(&self, item_type: &FieldType, array: &Bson, keys: &[String]) -> Result<Vec<Bson>> {
        let mut cleaned = Vec::new();
        for (index, item) in array.as_array().into_iter().flatten().enumerate() {
            let item_keys = [keys, &[index.to_string()]].concat();
            if let Some(item) = self.clean(item_type, None, defined(Some(item)), array, item_keys).await? {
                cleaned.push(item);
            }
        }
        Ok(cleaned)
    }

    /// `cleanType`: the type's clean, the schema's `__clean`, the default and the field's clean,
    /// then the type's clean again if any of those ran.
    async fn clean_type(&self, field_type: &FieldType, field: Option<&Field>, mut value: Option<Bson>, current_doc: &Bson, keys: &[String]) -> Result<Option<Bson>> {
        let info = || self.info(current_doc, keys);
        let not_nil = |value: &mut Bson| !js::is_nil(Some(value));
        if let Some(defined) = value.take_if(not_nil) {
            value = types::clean(field_type, defined, self.options, info).await?;
        }
        let mut clean_again = false;
        if let (FieldType::Schema(schema), Some(Bson::Document(_))) = (field_type, &value)
            && let Some(clean_object) = &schema.0.clean
        {
            clean_again = true;
            value = undefined_as_none(clean_object(value, info()).await?);
        }
        if js::is_nil(value.as_ref()) && let Some(default_value) = field.and_then(|field| field.default_value.as_ref()) {
            match default_value {
                DefaultValue::Value(default) if !js::is_nil(Some(default)) => {
                    clean_again = true;
                    value = Some(default.clone());
                }
                DefaultValue::Value(_) => {}
                DefaultValue::Function(default) => {
                    clean_again = true;
                    value = undefined_as_none(default(info()).await?);
                }
            }
        }
        if let Some(clean_field) = field.and_then(|field| field.clean.as_ref()) {
            clean_again = true;
            value = undefined_as_none(clean_field(value, info()).await?);
        }
        if clean_again && let Some(defined) = value.take_if(not_nil) {
            value = types::clean(field_type, defined, self.options, info).await?;
        }
        Ok(undefined_as_none(value))
    }
}

fn undefined_as_none(value: Option<Bson>) -> Option<Bson> {
    value.filter(|value| !matches!(value, Bson::Undefined))
}
