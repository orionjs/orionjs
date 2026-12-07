//! `getValidationErrors/index.test.ts`, `getError/index.test.ts`, `validate.test.ts`,
//! `getFieldLabels.test.ts`, and the error values and order checked against JS.

use bson::{Bson, bson, doc};
use orionrs_core::{Error, ValidationCode};
use serde_json::json;

use super::{errors, pairs};
use crate::{CustomType, Field, FieldType, Schema, ValidateOptions};

fn car() -> Schema {
    Schema::new().field("brand", Field::string()).field("model", Field::string())
}

fn person_schema() -> Schema {
    let friend = Schema::new().field("firstName", Field::string());
    Schema::new()
        .field("firstName", Field::string())
        .field("lastName", Field::string().optional())
        .field("friends", Field::array(friend))
        .field("car", Field::schema(car()).optional())
}

#[tokio::test]
async fn returns_nothing_when_object_is_valid() {
    let value = bson!({"firstName": "Nicolás", "lastName": "López", "friends": [{"firstName": "Roberto"}, {"firstName": "Joaquin"}], "car": {"brand": "Nissan", "model": "Kicks"}});
    assert_eq!(errors(&person_schema(), value).await, pairs(&[]));
    assert_eq!(errors(&Schema::new(), bson!({})).await, pairs(&[]));
}

#[tokio::test]
async fn returns_the_respective_errors() {
    let value = bson!({"lastName": "López", "friends": [{"lastName": "Zibert"}, {"firstName": "Joaquin"}]});
    assert_eq!(errors(&person_schema(), value).await, pairs(&[("firstName", "required"), ("friends.0.firstName", "required"), ("friends.0.lastName", "notInSchema")]));
}

#[tokio::test]
async fn omits_required_if_specified() {
    let value = bson!({"lastName": "López", "friends": [{}, {"firstName": "Joaquin"}]});
    let options = ValidateOptions { omit_required: true };
    person_schema().validate_with_options(&value, options).await.unwrap();
}

#[tokio::test]
async fn gives_error_when_a_document_field_is_not_present_in_schema() {
    let schema = Schema::new().field("name", Field::string());
    assert_eq!(errors(&schema, bson!({"name": "Nicolás López", "age": 25})).await, pairs(&[("age", "notInSchema")]));
}

#[tokio::test]
async fn optional_arrays_and_objects() {
    let schema = Schema::new().field("name", Field::string()).field("tags", Field::array(FieldType::String).optional());
    assert_eq!(errors(&schema, bson!({"name": "Nicolás López", "tags": []})).await, pairs(&[]));
    let value = bson!({"firstName": "Nicolás", "lastName": "López", "friends": [{"firstName": "Joaquin"}], "car": {"brand": "Nissan"}});
    assert_eq!(errors(&person_schema(), value).await, pairs(&[("car.model", "required")]));
}

#[tokio::test]
async fn can_check_errors_in_deeply_nested_keys() {
    let children = Schema::new().field("name", Field::string()).field("car", Field::schema(car()).optional());
    let mother = Schema::new().field("name", Field::string()).field("children", Field::array(children)).field("car", car());
    let family = Schema::new().field("name", Field::string()).field("mother", mother);
    let schema = Schema::new().field("name", Field::string()).field("family", family);
    let value = bson!({
        "name": "Nicolás",
        "family": {
            "name": "López",
            "mother": {
                "name": "Paula",
                "car": {"model": "Wrangler"},
                "children": [{"name": "Paula", "car": {"brand": "Citroën"}}, {"name": "Diego", "age": 21}],
            },
        },
    });
    // In schema order: `children` before `car`.
    let expected = [("family.mother.children.0.car.model", "required"), ("family.mother.children.1.age", "notInSchema"), ("family.mother.car.brand", "required")];
    assert_eq!(errors(&schema, value).await, pairs(&expected));
}

#[tokio::test]
async fn run_validate_when_field_is_optional_and_no_value_is_passed() {
    let person = Schema::new()
        .field("name", Field::string().optional().validate(|_, _| async { Ok(Some("No".into())) }))
        .validate_object(|value, _| async move { Ok(value.is_none_or(|value| value == Bson::Null).then(|| "No object".into())) });
    let schema = Schema::new().field("person", Field::schema(person).optional()).field("number", Field::number().validate(|_, _| async { Ok(Some("No".into())) }));

    assert_eq!(errors(&schema, bson!({"person": {"name": null}})).await, pairs(&[("person.name", "No"), ("number", "required")]));
    assert_eq!(errors(&schema, bson!({"person": null, "number": null})).await, pairs(&[("person", "No object"), ("number", "required")]));
    assert_eq!(errors(&schema, bson!({"number": 123})).await, pairs(&[("person", "No object"), ("number", "No")]));
}

#[tokio::test]
async fn can_validate_object_type_with_validate_object() {
    let person = Schema::new()
        .field("name", Field::string())
        .validate_object(|value, _| async move { Ok((value.unwrap().as_document().unwrap().get_str("name") != Ok("Nicolás")).then(|| "no".into())) });
    let schema = Schema::new().field("person", person);
    assert_eq!(errors(&schema, bson!({"person": {"name": "Nicolás"}})).await, pairs(&[]));
    assert_eq!(errors(&schema, bson!({"person": {"name": "Joaquin"}})).await, pairs(&[("person", "no")]));
}

#[tokio::test]
async fn skip_child_validation_if_specified() {
    let person = Schema::new()
        .field("firstName", Field::string())
        .field("lastName", Field::string())
        .skip_child_validation(|value, _| async move { Ok(value.as_document().unwrap().get_str("firstName") == Ok("Nicolás")) });
    let schema = Schema::new().field("persons", Field::array(person));
    assert_eq!(errors(&schema, bson!({"persons": [{"firstName": "Nicolás"}]})).await, pairs(&[]));
    assert_eq!(errors(&schema, bson!({"persons": [{"firstName": "Joaquin"}]})).await, pairs(&[("persons.0.lastName", "required")]));
}

#[tokio::test]
async fn custom_validation_can_return_an_error_object() {
    let schema = Schema::new().field("person", Field::blackbox().validate(|_, _| async { Ok(Some(crate::json_code(json!({"name": "required", "lastName": "tooShort"})))) }));
    assert_eq!(errors(&schema, bson!({"person": {"lastName": "López"}})).await, pairs(&[("person.name", "required"), ("person.lastName", "tooShort")]));

    let complex = json!({"name": "required", "car.name": "required", "friends": [{"name": "required"}]});
    let schema = Schema::new().field("person", Field::blackbox().validate(move |_, _| {
        let complex = complex.clone();
        async move { Ok(Some(crate::json_code(complex))) }
    }));
    let expected = [("person.name", "required"), ("person.car.name", "required"), ("person.friends.0.name", "required")];
    assert_eq!(errors(&schema, bson!({"person": {"lastName": "López"}})).await, pairs(&expected));
}

#[tokio::test]
async fn allow_to_set_type_any() {
    let schema = Schema::new().field("person", Field::any());
    assert_eq!(errors(&schema, bson!({"person": {"lastName": "López"}})).await, pairs(&[]));
}

#[tokio::test]
async fn pass_current_doc_validating() {
    let item = Schema::new().field(
        "name",
        Field::string().validate(|_, info| async move {
            assert_eq!(info.current_doc, bson!({"name": "Nicolás"}));
            assert_eq!(info.keys, ["items", "0", "name"]);
            Ok(None)
        }),
    );
    let schema = Schema::new().field(
        "items",
        Field::array(item).validate(|value, info| async move {
            assert_eq!(value, Some(bson!([{"name": "Nicolás"}])));
            assert_eq!(info.current_doc, bson!({"items": [{"name": "Nicolás"}]}));
            Ok(None)
        }),
    );
    assert_eq!(errors(&schema, bson!({"items": [{"name": "Nicolás"}]})).await, pairs(&[]));
}

#[tokio::test]
async fn custom_types_validate_and_clean() {
    let hello = CustomType::new("customValidator").validate(|_, _| async { Ok(Some("hello".into())) });
    assert_eq!(errors(&Schema::new().field("a", hello), bson!({"a": "A string"})).await, pairs(&[("a", "hello")]));

    let upper = CustomType::new("upper").clean(|value, _| async move { Ok(value.map(|value| value.as_str().unwrap().to_uppercase().into())) });
    let schema = Schema::new().field("a", Field::new(upper).default_value("x"));
    assert_eq!(schema.clean(doc! {"a": "b"}).await.unwrap(), bson!({"a": "B"}));
    assert_eq!(schema.clean(doc! {}).await.unwrap(), bson!({"a": "X"}));
}

#[tokio::test]
async fn validate_throws_a_validation_error() {
    let schema = Schema::new().field("firstName", Field::string()).field("lastName", Field::string().optional());
    schema.validate(&bson!({"firstName": "Nicolás", "lastName": "López"})).await.unwrap();
    let error = schema.validate(&bson!({"lastName": "López"})).await.unwrap_err();
    assert_eq!(error.code(), Some("validationError"));
    assert_eq!(error.message(), "Validation Error: {firstName: required}");
}

#[tokio::test]
async fn a_failing_validator_fails_the_validation() {
    let schema = Schema::new().field("a", Field::string().validate(|_, _| async { Err(Error::internal("msg")) }));
    let error = schema.validate(&bson!({"a": "x"})).await.unwrap_err();
    assert!(matches!(error, Error::Internal(message) if message == "msg"));
}

/// What JS validators return besides strings, and how `ValidationError` prints and sends it.
#[tokio::test]
async fn non_string_codes_like_js() {
    let returning = |code: ValidationCode| Schema::new().field("a", Field::string().validate(move |_, _| {
        let code = code.clone();
        async move { Ok(Some(code)) }
    }));
    let check = async |code: ValidationCode, message: &str, info: serde_json::Value| {
        let schema = returning(code);
        match schema.validate(&bson!({"a": "x"})).await {
            Ok(()) => assert_eq!(message, ""),
            Err(error) => {
                assert_eq!(error.message(), message);
                assert_eq!(error.info().unwrap()["validationErrors"], info);
            }
        }
    };
    check(ValidationCode::error("msg"), "Validation Error: {a: Error: msg}", json!({"a": {}})).await;
    check(crate::json_code(json!(123)), "Validation Error: {a: 123}", json!({"a": 123})).await;
    check(crate::json_code(json!(1.5)), "Validation Error: {a: 1.5}", json!({"a": 1.5})).await;
    check(crate::json_code(json!(true)), "Validation Error: {a: true}", json!({"a": true})).await;
    check(crate::json_code(json!({})), "Validation Error: {a: [object Object]}", json!({"a": {}})).await;
    check(crate::json_code(json!([])), "Validation Error: {a: }", json!({"a": []})).await;
    check(crate::json_code(json!(["x", "y"])), "Validation Error: {a.0: x, a.1: y}", json!({"a.0": "x", "a.1": "y"})).await;
    check(crate::json_code(json!(0)), "", json!(null)).await;
    check(ValidationCode::new(""), "", json!(null)).await;
    let object = json!({"z": "r", "b": {"c": "q"}, "1": "n", "n": null});
    check(crate::json_code(object), "Validation Error: {a.1: n, a.z: r, a.b.c: q, a.n: null}", json!({"a.1": "n", "a.z": "r", "a.b.c": "q", "a.n": null})).await;
}

#[tokio::test]
async fn errors_in_js_key_order() {
    let schema = Schema::new().field("b", Field::string()).field("2", Field::string()).field("1", Field::string());
    assert_eq!(errors(&schema, bson!({})).await, pairs(&[("1", "required"), ("2", "required"), ("b", "required")]));
    let root = FieldType::array(FieldType::String).validation_errors(&bson!([1, null, "a"])).await.unwrap();
    assert_eq!(root, [("0".to_owned(), ValidationCode::from("notAString")), ("1".to_owned(), ValidationCode::from("required"))]);
    // A later key replaces an earlier one in its place.
    let schema = Schema::new()
        .field("a", Field::blackbox().validate(|_, _| async { Ok(Some(crate::json_code(json!({"b": "x"})))) }))
        .field("a.b", Field::string());
    assert_eq!(errors(&schema, bson!({"a": {}})).await, pairs(&[("a.b", "required")]));
}

#[tokio::test]
async fn root_errors_have_an_empty_key() {
    let schema = Schema::new().field("a", Field::string());
    assert_eq!(errors(&schema, Bson::String("x".into())).await, pairs(&[("", "notAnObject")]));
    assert_eq!(errors(&schema, Bson::Null).await, pairs(&[("", "required")]));
    assert_eq!(errors(&schema, Bson::Undefined).await, pairs(&[("", "required")]));
    let schema = Schema::new().field("a", Field::string().optional()).validate_object(|_, _| async { Ok(Some("root".into())) });
    assert_eq!(errors(&schema, bson!({})).await, pairs(&[("", "root")]));
}

#[tokio::test]
async fn an_undefined_key_is_still_a_key() {
    let schema = Schema::new().field("a", Field::string().optional());
    assert_eq!(errors(&schema, Bson::Document(doc! {"b": Bson::Undefined})).await, pairs(&[("b", "notInSchema")]));
    assert_eq!(errors(&schema, Bson::Document(doc! {"a": Bson::Undefined})).await, pairs(&[]));
}

#[tokio::test]
async fn nested_type_errors() {
    let schema = Schema::new().field("a", Field::array(Schema::new().field("b", Field::string())));
    assert_eq!(errors(&schema, bson!({"a": [{"b": 1}, "x", null]})).await, pairs(&[("a.0.b", "notAString"), ("a.1", "notAnObject"), ("a.2", "required")]));
    let schema = Schema::new().field("a", Field::array(FieldType::array(FieldType::String)));
    assert_eq!(errors(&schema, bson!({"a": ["x", ["y", 2]]})).await, pairs(&[("a.0", "notAnArray"), ("a.1.1", "notAString")]));
    let schema = Schema::new().field("a", Field::schema(Schema::new().field("b", Field::string())).validate(|_, _| async { Ok(Some("bad".into())) }));
    assert_eq!(errors(&schema, bson!({"a": {}})).await, pairs(&[("a", "bad")]));
    // Arrays have no length limits.
    let schema = Schema::new().field("a", Field::array(FieldType::String).min(1.0));
    assert_eq!(errors(&schema, bson!({"a": []})).await, pairs(&[]));
}

#[tokio::test]
async fn labels_of_the_keys_with_errors() {
    let address = Schema::new().field("street", Field::string().label("Street Address")).field("city", Field::string().label("City Name"));
    let tag = Schema::new().field("name", Field::string().label("Tag Name"));
    let schema = Schema::new()
        .field("name", Field::string().label("Full Name"))
        .field("age", Field::number().label("Age in Years"))
        .field("email", Field::string().optional())
        .field("address", Field::schema(address).label("Home Address"))
        .field("tags", Field::array(tag).label("Tags"));

    let mut labels = Vec::new();
    schema.labels("", &mut labels);
    let expected = [("name", "Full Name"), ("age", "Age in Years"), ("address", "Home Address"), ("address.street", "Street Address"), ("address.city", "City Name"), ("tags", "Tags"), ("tags.name", "Tag Name")];
    assert_eq!(labels, pairs(&expected));

    let error = schema.validate(&bson!({"address": {"city": "Santiago"}, "tags": [{}], "age": 3})).await.unwrap_err();
    let info = error.info().unwrap();
    assert_eq!(info["validationErrors"], json!({"name": "required", "address.street": "required", "tags.0.name": "required"}));
    // `tags.0.name` has no label: JS labels have no indexes.
    assert_eq!(info["labels"], json!({"name": "Full Name", "address.street": "Street Address"}));
}
