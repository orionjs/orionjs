//! Ports of the `@orion-js/schema` tests, plus the behaviors checked against it by hand (the
//! expected values come from running the JS code).

mod clean;
mod field_types;
mod js;
mod validate;

use bson::Bson;

use crate::{Field, Schema};

/// The errors as `(key, code)`, to compare with the JS object.
async fn errors(schema: &Schema, value: Bson) -> Vec<(String, String)> {
    let errors = schema.validation_errors(&value).await.unwrap();
    errors.into_iter().map(|(key, code)| (key, code.as_str().to_owned())).collect()
}

fn pairs(expected: &[(&str, &str)]) -> Vec<(String, String)> {
    expected.iter().map(|(key, code)| ((*key).to_owned(), (*code).to_owned())).collect()
}

/// The code of `field.validate(value)`, run on a schema with only that field.
async fn type_error(field: Field, value: Bson) -> Option<String> {
    let schema = Schema::new().field("a", field);
    errors(&schema, bson::bson!({"a": value})).await.into_iter().find(|(key, _)| key == "a").map(|(_, code)| code)
}

/// `field.clean(value)`, run on a schema with only that field. `None` is `undefined`.
async fn cleaned(field: Field, value: Bson) -> Option<Bson> {
    let schema = Schema::new().field("a", field);
    let cleaned = schema.clean(bson::bson!({"a": value})).await.unwrap();
    cleaned.as_document().unwrap().get("a").cloned()
}
