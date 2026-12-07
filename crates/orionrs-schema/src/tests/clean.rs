//! `clean/index.test.ts`, `cleanAndValidate.test.ts` and other clean behaviors of JS.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use bson::{Bson, bson, doc};
use orionrs_core::Error;

use crate::{CleanOptions, Field, FieldType, Schema};

#[tokio::test]
async fn autoconverts_values() {
    let schema = Schema::new().field("number", Field::number()).field("string", Field::string()).field("string2", Field::string());
    let cleaned = schema.clean(doc! {"number": "12", "string": 12, "string2": "string "}).await.unwrap();
    assert_eq!(cleaned, bson!({"number": 12, "string": "12", "string2": "string"}));
}

#[tokio::test]
async fn dont_autoconvert_values() {
    let schema = Schema::new().field("number", Field::number()).field("string", Field::string()).field("string2", Field::string());
    let options = CleanOptions { auto_convert: false, trim_strings: false, ..CleanOptions::default() };
    let cleaned = schema.clean_with_options(doc! {"number": "12", "string": 12, "string2": "string "}, options).await.unwrap();
    assert_eq!(cleaned, bson!({"number": "12", "string": 12, "string2": "string "}));
}

#[tokio::test]
async fn trimming_a_non_string_without_autoconvert_fails_like_js() {
    let schema = Schema::new().field("string", Field::string());
    let options = CleanOptions { auto_convert: false, ..CleanOptions::default() };
    let error = schema.clean_with_options(doc! {"string": 12}, options).await.unwrap_err();
    assert_eq!(error.message(), "Error cleaning field string, error: value.trim is not a function");
}

#[tokio::test]
async fn dont_remove_null_values() {
    let schema = Schema::new().field("string", Field::string());
    assert_eq!(schema.clean(doc! {"string": null}).await.unwrap(), bson!({"string": null}));
}

#[tokio::test]
async fn cleans_boolean_correctly() {
    let schema = ["a", "b", "c", "d", "e"].into_iter().fold(Schema::new(), |schema, key| schema.field(key, Field::boolean()));
    let cleaned = schema.clean(doc! {"a": 1, "b": "true", "c": 0, "d": true, "e": "false", "f": true}).await.unwrap();
    assert_eq!(cleaned, bson!({"a": true, "b": true, "c": false, "d": true, "e": false}));
}

#[tokio::test]
async fn trims_strings_and_filter_them() {
    let schema = Schema::new().field("aString", Field::string()).field("otherString", Field::string());
    let options = CleanOptions { remove_empty_strings: true, ..CleanOptions::default() };
    let cleaned = schema.clean_with_options(doc! {"aString": " 123 321 \n 123 \n\t d\t", "otherString": " "}, options).await.unwrap();
    assert_eq!(cleaned, bson!({"aString": "123 321 \n 123 \n\t d"}));
}

#[tokio::test]
async fn filter_fields_not_in_schema() {
    let schema = Schema::new().field("a", Field::string()).field("b", Field::string());
    assert_eq!(schema.clean(doc! {"b": "hi", "c": "hello"}).await.unwrap(), bson!({"b": "hi"}));
}

#[tokio::test]
async fn runs_autovalues_with_arrays() {
    let schema = Schema::new().field(
        "texts",
        Field::array(FieldType::String).clean(|values, _| async move {
            let values = values.unwrap().as_array().unwrap().iter().map(|value| Bson::String(format!("{} world", value.as_str().unwrap()))).collect();
            Ok(Some(Bson::Array(values)))
        }),
    );
    let cleaned = schema.clean(doc! {"texts": ["hello", "good bye"]}).await.unwrap();
    assert_eq!(cleaned, bson!({"texts": ["hello world", "good bye world"]}));
}

#[tokio::test]
async fn run_autovalue_when_field_is_not_present() {
    let schema = Schema::new().field("text", Field::string().clean(|_, _| async { Ok(Some("a value".into())) }));
    assert_eq!(schema.clean(doc! {}).await.unwrap(), bson!({"text": "a value"}));
}

#[tokio::test]
async fn returns_the_default_values() {
    let schema = Schema::new()
        .field("text", Field::string().default_value("hello").clean(|value, _| async move { Ok(Some(format!("{} world", value.unwrap().as_str().unwrap()).into())) }))
        .field("text1", Field::string().default_value("text1"))
        .field("text2", Field::string().default_value("text2"))
        .field("text3", Field::string())
        .field("text4", Field::string().default_with(|_| async { Ok(Some("afunc".into())) }));
    let cleaned = schema.clean(doc! {"text1": "pass"}).await.unwrap();
    assert_eq!(cleaned, bson!({"text": "hello world", "text1": "pass", "text2": "text2", "text4": "afunc"}));
}

#[tokio::test]
async fn run_deep_autovalues() {
    let deep = Schema::new().field("s", Field::string().clean(|_, _| async { Ok(Some("no".into())) }));
    let schema = Schema::new()
        .field(
            "text",
            Field::schema(deep.clone()).clean(|text, _| async move {
                let mut text = text.unwrap().as_document().unwrap().clone();
                text.insert("type", "text");
                Ok(Some(text.into()))
            }),
        )
        .field(
            "texts",
            Field::array(deep).clean(|texts, _| async move {
                let first = texts.unwrap().as_array().unwrap()[0].clone();
                Ok(Some(bson!([first, "yes"])))
            }),
        );
    let cleaned = schema.clean(doc! {"text": {"s": "objecttext"}, "texts": [{"s": "arraytext"}, {"s": "noa"}]}).await.unwrap();
    assert_eq!(cleaned, bson!({"text": {"s": "no"}, "texts": [{"s": "no"}, "yes"]}));
}

#[tokio::test]
async fn perform_custom_cleaning_from_clean_option_in_field() {
    let person = Schema::new().field(
        "name",
        Field::string().clean(|value, _| async move { Ok(if value.as_ref().and_then(Bson::as_str) == Some("Joaquin") { Some("Roberto".into()) } else { value }) }),
    );
    let schema = Schema::new().field("persons", Field::array(person));
    let cleaned = schema.clean(doc! {"persons": [{"name": "Nicolás"}, {"name": "Joaquin"}]}).await.unwrap();
    assert_eq!(cleaned, bson!({"persons": [{"name": "Nicolás"}, {"name": "Roberto"}]}));
}

fn joaquin_to_roberto(schema: Schema) -> Schema {
    schema.clean_object(|value, _| async move {
        let is_joaquin = value.as_ref().and_then(Bson::as_document).and_then(|value| value.get_str("name").ok()) == Some("Joaquin");
        Ok(if is_joaquin { Some(bson!({"name": "Roberto"})) } else { value })
    })
}

#[tokio::test]
async fn perform_custom_cleaning() {
    let person = joaquin_to_roberto(Schema::new().field("name", Field::string()));
    let schema = Schema::new().field("persons", Field::array(person));
    let cleaned = schema.clean(doc! {"persons": [{"name": "Nicolás"}, {"name": "Joaquin"}]}).await.unwrap();
    assert_eq!(cleaned, bson!({"persons": [{"name": "Nicolás"}, {"name": "Roberto"}]}));
}

#[tokio::test]
async fn perform_non_deep_custom_cleaning() {
    let schema = joaquin_to_roberto(Schema::new().field("name", Field::string()));
    assert_eq!(schema.clean(doc! {"name": "Joaquin"}).await.unwrap(), bson!({"name": "Roberto"}));
}

#[tokio::test]
async fn handle_errors_while_cleaning() {
    let schema = Schema::new().field("name", Field::string().clean(|_, _| async { Err(Error::user("an", "an error")) }));
    let error = schema.clean(doc! {"name": "Joaquin"}).await.unwrap_err();
    assert!(matches!(&error, Error::Internal(_)));
    assert_eq!(error.message(), "Error cleaning field name, error: an error");

    let schema = Schema::new().field("person", Schema::new().field("name", Field::string().clean(|_, _| async { Err(Error::internal("an error")) })));
    let error = schema.clean(doc! {"person": {"name": "Joaquin"}}).await.unwrap_err();
    assert_eq!(error.message(), "Error cleaning field person, error: Error cleaning field name, error: an error");
}

#[tokio::test]
async fn pass_current_doc_cleaning_arrays() {
    let item = Schema::new().field(
        "name",
        Field::string().clean(|name, info| async move {
            assert_eq!(info.current_doc, bson!({"name": "Nicolás"}));
            assert_eq!(info.keys, ["items", "0", "name"]);
            Ok(name)
        }),
    );
    let schema = Schema::new().field(
        "items",
        Field::array(item).clean(|items, info| async move {
            assert_eq!(info.current_doc, bson!({"items": [{"name": "Nicolás"}]}));
            assert_eq!(*info.doc, info.current_doc);
            Ok(items)
        }),
    );
    schema.clean(doc! {"items": [{"name": "Nicolás"}]}).await.unwrap();
}

#[tokio::test]
async fn omit_undefined_items_in_array() {
    let item = Schema::new().field("name", Field::string()).clean_object(|_, _| async { Ok(None) });
    let schema = Schema::new().field("items", Field::array(item));
    assert_eq!(schema.clean(doc! {"items": [{"name": "Nicolás"}]}).await.unwrap(), bson!({"items": []}));
}

#[tokio::test]
async fn cleans_when_no_argument_is_passed() {
    let schema = Schema::new().field("name", Field::string().clean(|_, _| async { Ok(Some("Nicolás".into())) }));
    assert_eq!(schema.clean(doc! {}).await.unwrap(), bson!({"name": "Nicolás"}));
}

#[tokio::test]
async fn on_blackbox_allow_use_of_custom_clean() {
    let schema = Schema::new().field("info", Field::blackbox().optional().clean(|_, _| async { Ok(Some(bson!({"hello": "world"}))) }));
    assert_eq!(schema.clean(doc! {"info": {"hello": "night"}}).await.unwrap(), bson!({"info": {"hello": "world"}}));
}

#[tokio::test]
async fn clean_object_runs_once_with_the_cleaned_fields() {
    let calls = Arc::new(AtomicUsize::new(0));
    let counter = calls.clone();
    let services = Schema::new().field("password", Field::string()).clean_object(move |value, _| {
        counter.fetch_add(1, Ordering::SeqCst);
        async move {
            let password = value.unwrap().as_document().unwrap().get_str("password").unwrap().to_owned();
            Ok(Some(bson!({"password": &password[..2], "other": 1})))
        }
    });
    let schema = Schema::new().field("services", services);
    assert_eq!(schema.clean(doc! {"services": {"password": "123456"}}).await.unwrap(), bson!({"services": {"password": "12"}}));
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn clean_and_validate_a_schema() {
    let schema = Schema::new().field("name", Field::string());
    assert_eq!(schema.clean_and_validate(doc! {"name": "John"}).await.unwrap(), bson!({"name": "John"}));

    let schema = Schema::new().field("age", Field::number());
    let error = schema.clean_and_validate(doc! {"age": "dsfadf"}).await.unwrap_err();
    let Error::Validation { errors, .. } = &error else { panic!("{error:?}") };
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].0, "age");
    assert_eq!(errors[0].1, "notANumber");
    // `Number('dsfadf')` is `NaN`, a double.
    assert!(FieldType::Number.clean("dsfadf").await.unwrap().as_f64().unwrap().is_nan());
}

#[tokio::test]
async fn clean_and_validate_just_field_types() {
    assert_eq!(FieldType::Boolean.clean_and_validate(true).await.unwrap(), Bson::Boolean(true));
}

#[tokio::test]
async fn returns_falsy_roots_as_they_are() {
    let schema = Schema::new().field("a", Field::string());
    assert_eq!(schema.clean(Bson::Undefined).await.unwrap(), Bson::Undefined);
    assert_eq!(schema.clean(Bson::Null).await.unwrap(), Bson::Null);
    assert_eq!(FieldType::String.clean("").await.unwrap(), Bson::String(String::new()));
    assert_eq!(FieldType::String.clean("  x ").await.unwrap(), Bson::String("x".into()));
    assert_eq!(FieldType::Number.clean(0.0).await.unwrap(), Bson::Int32(0));
}

#[tokio::test]
async fn arrays_root_and_nested() {
    let cleaned = FieldType::array(FieldType::String).clean(bson!([1, null, " a "])).await.unwrap();
    assert_eq!(cleaned, bson!(["1", null, "a"]));
    let schema = Schema::new().field("a", Field::array(FieldType::String)).field("b", Field::array(FieldType::String));
    assert_eq!(schema.clean(doc! {"a": "x", "b": null}).await.unwrap(), bson!({"a": ["x"], "b": null}));
    let schema = Schema::new().field("a", Field::array(FieldType::array(FieldType::String)));
    assert_eq!(schema.clean(doc! {"a": ["x", ["y", 2]]}).await.unwrap(), bson!({"a": [["x"], ["y", "2"]]}));
    let options = CleanOptions { remove_empty_strings: true, ..CleanOptions::default() };
    let schema = Schema::new().field("a", Field::array(FieldType::String));
    assert_eq!(schema.clean_with_options(doc! {"a": [" ", "x"]}, options).await.unwrap(), bson!({"a": ["x"]}));
}

#[tokio::test]
async fn nested_objects_and_their_defaults() {
    let nested = Schema::new().field("b", Field::string().default_value("d"));
    let schema = Schema::new().field("a", nested.clone());
    assert_eq!(schema.clean(doc! {}).await.unwrap(), bson!({}));
    assert_eq!(schema.clean(doc! {"a": "x"}).await.unwrap(), bson!({"a": "x"}));
    // The default of the object isn't cleaned field by field: `b` gets no default.
    let schema = Schema::new().field("a", Field::schema(nested).default_value(doc! {"c": 1}));
    assert_eq!(schema.clean(doc! {}).await.unwrap(), bson!({"a": {}}));
}

#[tokio::test]
async fn undefined_and_null_in_custom_cleans() {
    let schema = Schema::new()
        .field("a", Field::string().clean(|_, _| async { Ok(None) }))
        .field("b", Field::string().clean(|_, _| async { Ok(Some(Bson::Null)) }))
        .field("c", Field::string().default_value("x").clean(|value, _| async move { Ok(Some(format!("{}!", value.unwrap().as_str().unwrap()).into())) }))
        .field("d", Field::string().clean(|value, _| async move { Ok(Some(if value.is_none() { "U" } else { "N" }.into())) }))
        .field("e", Field::string().clean(|value, _| async move { Ok(Some(if value.is_none() { "U" } else { "N" }.into())) }));
    let cleaned = schema.clean(doc! {"a": "x", "b": "y", "c": null, "e": null}).await.unwrap();
    assert_eq!(cleaned, bson!({"b": null, "c": "x!", "d": "U", "e": "N"}));
}

#[tokio::test]
async fn null_default_does_nothing() {
    let schema = Schema::new().field("a", Field::string().default_value(Bson::Null));
    assert_eq!(schema.clean(doc! {}).await.unwrap(), bson!({}));
}

#[tokio::test]
async fn keys_in_js_order() {
    let schema = Schema::new().field("b", Field::string()).field("2", Field::string()).field("1", Field::string()).field("box", Field::blackbox());
    let cleaned = schema.clean(doc! {"b": "b", "1": "1", "2": "2", "box": {"z": 1, "10": 2, "3": 3}}).await.unwrap();
    let keys: Vec<&String> = cleaned.as_document().unwrap().keys().collect();
    assert_eq!(keys, ["1", "2", "b", "box"]);
    let box_keys: Vec<&String> = cleaned.as_document().unwrap().get_document("box").unwrap().keys().collect();
    assert_eq!(box_keys, ["3", "10", "z"]);
}

#[tokio::test]
async fn stores_numbers_like_the_node_driver() {
    let schema = Schema::new().field("box", Field::blackbox()).field("n", Field::number()).field("i", Field::integer());
    let input = doc! {"box": {"a": 1_i64, "b": 2.0, "c": 2.5, "d": 3_000_000_000_i64, "e": -0.0}, "n": "7", "i": 4_i64};
    let cleaned = schema.clean(input).await.unwrap();
    let cleaned = cleaned.as_document().unwrap();
    let blackbox = cleaned.get_document("box").unwrap();
    assert_eq!(blackbox.get("a"), Some(&Bson::Int32(1)));
    assert_eq!(blackbox.get("b"), Some(&Bson::Int32(2)));
    assert_eq!(blackbox.get("c"), Some(&Bson::Double(2.5)));
    assert_eq!(blackbox.get("d"), Some(&Bson::Double(3_000_000_000.0)));
    assert!(matches!(blackbox.get("e"), Some(Bson::Double(zero)) if zero.is_sign_negative()));
    assert_eq!(cleaned.get("n"), Some(&Bson::Int32(7)));
    assert_eq!(cleaned.get("i"), Some(&Bson::Int32(4)));
}

#[tokio::test]
async fn parses_json_into_a_type() {
    #[derive(serde::Deserialize, Debug, PartialEq)]
    struct Params {
        name: String,
        count: i64,
        at: bson::DateTime,
    }
    let schema = Schema::new().field("name", Field::string()).field("count", Field::integer().default_value(1)).field("at", Field::date());
    let params: Params = schema.parse(serde_json::json!({"name": " x ", "at": "2020-01-01", "extra": true})).await.unwrap();
    assert_eq!(params, Params { name: "x".into(), count: 1, at: bson::DateTime::from_millis(1_577_836_800_000) });

    let error = schema.parse::<Params>(serde_json::json!({"count": 1.5})).await.unwrap_err();
    assert_eq!(error.message(), "Validation Error: {name: required, count: notAnInteger, at: required}");
}
