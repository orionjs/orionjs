use serde_json::json;

use super::{Validator, is_email};
use crate::{Error, ValidationCode};

fn errors(validator: &Validator) -> Vec<(String, String)> {
    validator.errors().iter().map(|(key, code)| (key.clone(), code.to_string())).collect()
}

fn pairs(expected: &[(&str, &str)]) -> Vec<(String, String)> {
    expected.iter().map(|(key, code)| ((*key).to_string(), (*code).to_string())).collect()
}

/// The `string` type: lengths and allowed values come before the empty string check, so a
/// required `""` with a `min` is `stringTooShort`, as in JS.
#[test]
fn validates_strings_like_orionjs() {
    let mut validator = Validator::new();
    validator.string("missing", None::<&str>).required();
    validator.string("optional", None::<&str>).min_len(3);
    validator.string("empty", Some("")).required();
    validator.string("emptyOptional", Some(""));
    validator.string("emptyWithMin", Some("")).required().min_len(3);
    validator.string("long", Some("abcd")).max_len(3);
    validator.string("emoji", Some("😀😀")).max_len(3);
    validator.string("sortType", Some("up")).one_of(["asc", "desc"]);
    validator.string("sortBy", Some("name")).one_of(vec![String::from("name")]);
    validator.string("ok", Some("abc")).required().min_len(3).max_len(3);
    let expected = [
        ("missing", "required"),
        ("empty", "required"),
        ("emptyWithMin", "stringTooShort"),
        ("long", "stringTooLong"),
        ("emoji", "stringTooLong"),
        ("sortType", "notAnAllowedValue"),
    ];
    assert_eq!(errors(&validator), pairs(&expected));
}

/// The `number` and `integer` types.
#[test]
fn validates_numbers_like_orionjs() {
    let mut validator = Validator::new();
    validator.number("missing", None::<f64>).required();
    validator.number("nan", Some(f64::NAN)).required();
    validator.number("infinity", Some(f64::INFINITY));
    validator.integer("decimal", Some(1.5)).min(0);
    validator.integer("page", Some(0_i64)).min(1);
    validator.integer("limit", Some(201_i64)).min(0).max(200);
    validator.number("ok", Some(&2.5)).min(0).max(200);
    validator.integer("optional", None::<i64>).min(1);
    let expected = [
        ("missing", "required"),
        ("nan", "notANumber"),
        ("infinity", "notANumber"),
        ("decimal", "notAnInteger"),
        ("page", "numberTooSmall"),
        ("limit", "numberTooBig"),
    ];
    assert_eq!(errors(&validator), pairs(&expected));
}

/// The `email` type: an empty optional email is valid.
#[test]
fn validates_emails_like_orionjs() {
    let mut validator = Validator::new();
    validator.email("missing", None::<&str>).required();
    validator.email("empty", Some("")).required();
    validator.email("emptyOptional", Some(""));
    validator.email("bad", Some("ana@"));
    validator.email("ok", Some("ana@example.com")).required();
    let expected = [("missing", "required"), ("empty", "required"), ("bad", "notAnEmail")];
    assert_eq!(errors(&validator), pairs(&expected));
}

#[test]
fn matches_the_orionjs_email_regex() {
    for email in ["ana@example.com", "a.b-c+d@sub.example.co", "\"a b@c\"@example.com", "x@[127.0.0.1]", "ñandú@example.com"] {
        assert!(is_email(email), "{email}");
    }
    for email in ["", "ana", "ana@example", "ana@example.c", "a..b@example.com", ".a@example.com", "a b@example.com", "ana@exa_mple.com", "ana@example.c0m", "x@[127.0.0]", "x@[1234.0.0.1]", "\"\"@example.com", "a@b@example.com"] {
        assert!(!is_email(email), "{email}");
    }
}

/// Nested keys are dotted, list items are indexed, a key keeps its first error and a value with
/// an error isn't validated inside.
#[test]
fn reports_nested_keys_in_order() {
    struct Location {
        lat: Option<f64>,
        lng: Option<f64>,
    }
    let location = Location { lat: Some(-33.4), lng: None };
    let branches: Vec<Option<&str>> = vec![Some("a"), None, Some("")];
    let empty: Vec<Option<&str>> = Vec::new();
    let mut validator = Validator::new();
    validator.nest("missing", None::<&Location>, |_, _| unreachable!());
    validator.nest("locationInput", Some(&location), |validator, location| {
        validator.nest("location", Some(location), |validator, location| {
            validator.required("lat", location.lat.as_ref());
            validator.required("lng", location.lng.as_ref());
            validator.number("lng", location.lng).required();
        });
    });
    validator.list("branches", Some(&branches), |validator, branch| {
        if validator.required("", branch.as_ref()) {
            validator.string("", *branch).required();
        }
    });
    if empty.is_empty() {
        validator.push("other", ValidationCode::error("There should be at least 1 branch for experiment"));
    }
    validator.list("other", Some(empty.as_slice()), |_, _| unreachable!());
    validator.list("single", Some([&location]), |validator, location| {
        validator.required("lng", location.lng.as_ref());
    });
    let expected = [
        ("locationInput.location.lng", "required"),
        ("branches.1", "required"),
        ("branches.2", "required"),
        ("other", "Error: There should be at least 1 branch for experiment"),
        ("single.0.lng", "required"),
    ];
    assert_eq!(errors(&validator), pairs(&expected));
    assert!(validator.has_error("other"));
    assert!(!validator.has_error("branches"));
}

/// A `blackbox` field: any object, or `notAnObject`.
#[test]
fn validates_objects_like_orionjs() {
    let (object, list, null) = (json!({"a": 1}), json!([1]), json!(null));
    let mut validator = Validator::new();
    validator.object("object", Some(&object)).required();
    validator.object("list", Some(&list));
    validator.object("null", Some(&null)).required();
    validator.object("optional", None);
    validator.object("missing", None).required();
    let expected = [("list", "notAnObject"), ("null", "required"), ("missing", "required")];
    assert_eq!(errors(&validator), pairs(&expected));
}

#[test]
fn finishes_with_the_orionjs_error() {
    assert!(Validator::new().finish().is_ok());
    let mut validator = Validator::new();
    validator.label("name", "Nombre").label("url", "URL");
    validator.nest("person", Some(&()), |validator, ()| {
        validator.label("age", "Edad");
        validator.integer("age", Some(-1)).min(0);
    });
    validator.string("name", None::<String>).required();
    validator.push("taken", "notUnique");
    let error = validator.finish().unwrap_err();
    assert_eq!(error.message(), "Validation Error: {person.age: numberTooSmall, name: required, taken: notUnique}");
    let Error::Validation { labels, .. } = &error else { panic!("{error:?}") };
    assert_eq!(labels, &[("person.age".to_string(), "Edad".to_string()), ("name".to_string(), "Nombre".to_string())]);
    let body = error.info().unwrap();
    assert_eq!(body["validationErrors"], json!({"person.age": "numberTooSmall", "name": "required", "taken": "notUnique"}));
}
