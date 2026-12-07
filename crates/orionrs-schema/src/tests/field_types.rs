//! `fieldTypes/*.test.ts`, and the clean of each type checked against JS.

use bson::{Bson, DateTime, bson, doc};

use super::{cleaned, type_error};
use crate::{CleanOptions, Field, FieldType, Schema};

#[expect(clippy::unnecessary_wraps, reason = "compared with what `type_error` returns")]
fn code(code: &str) -> Option<String> {
    Some(code.to_owned())
}

fn date(iso: &str) -> Bson {
    Bson::DateTime(DateTime::parse_rfc3339_str(iso).unwrap())
}

#[tokio::test]
async fn id() {
    for value in [Bson::Boolean(false), date("2020-01-01T00:00:00Z"), Bson::Double(f64::NAN), Bson::Double(1.01), Bson::Double(f64::INFINITY)] {
        assert_eq!(type_error(Field::id(), value).await, code("notAnId"));
    }
    assert_eq!(type_error(Field::id(), "helloworld".into()).await, None);
    assert_eq!(type_error(Field::id(), "123456".into()).await, None);
    assert_eq!(type_error(Field::id(), 3.into()).await, None);
    assert_eq!(cleaned(Field::id(), 1234.into()).await, Some("1234".into()));
    assert_eq!(cleaned(Field::id(), " x ".into()).await, Some("x".into()));
    assert_eq!(cleaned(Field::id(), 1.5.into()).await, Some(1.5.into()));
    let schema = Schema::new().field("a", Field::id());
    let options = CleanOptions { remove_empty_strings: true, ..CleanOptions::default() };
    assert_eq!(schema.clean_with_options(doc! {"a": "  "}, options).await.unwrap(), bson!({}));
}

#[tokio::test]
async fn any() {
    for value in [bson!({"name": null}), bson!({"name": "Nicolás"}), 1.into(), "string".into(), bson!(["hello"])] {
        assert_eq!(type_error(Field::any(), value).await, None);
    }
    assert_eq!(cleaned(Field::any(), " x ".into()).await, Some(" x ".into()));
}

#[tokio::test]
async fn array() {
    for value in ["a string".into(), date("2020-01-01T00:00:00Z"), bson!({"anObject": true})] {
        assert_eq!(type_error(Field::array(FieldType::Any), value).await, code("notAnArray"));
    }
    assert_eq!(type_error(Field::array(FieldType::Any), bson!(["hello"])).await, None);
    assert_eq!(type_error(Field::array(FieldType::Any), bson!([])).await, None);
    assert_eq!(cleaned(Field::array(FieldType::Any), "a string".into()).await, Some(bson!(["a string"])));
    assert_eq!(cleaned(Field::array(FieldType::Any), bson!({"anObject": true})).await, Some(bson!([{"anObject": true}])));
}

#[tokio::test]
async fn blackbox() {
    for value in ["a string".into(), date("2020-01-01T00:00:00Z"), bson!([]), bson!([1])] {
        assert_eq!(type_error(Field::blackbox(), value).await, code("notAnObject"));
    }
    assert_eq!(type_error(Field::blackbox(), bson!({"name": null})).await, None);
    assert_eq!(type_error(Field::blackbox(), bson!({"name": "Nicolás"})).await, None);
    // Nothing inside is cleaned.
    assert_eq!(cleaned(Field::blackbox(), bson!({"b": " x ", "c": {"d": 1}})).await, Some(bson!({"b": " x ", "c": {"d": 1}})));
}

#[tokio::test]
async fn boolean() {
    for value in [bson!(["Hello"]), bson!({"name": "Nicolás"}), date("2020-01-01T00:00:00Z"), 1.into()] {
        assert_eq!(type_error(Field::boolean(), value).await, code("notABoolean"));
    }
    assert_eq!(type_error(Field::boolean(), true.into()).await, None);
    assert_eq!(type_error(Field::boolean(), false.into()).await, None);

    let cases: [(Bson, Bson); 10] = [
        ("hello".into(), "hello".into()),
        ("true".into(), true.into()),
        ("false".into(), false.into()),
        (1.into(), true.into()),
        (0.into(), false.into()),
        (true.into(), true.into()),
        (false.into(), false.into()),
        (f64::NAN.into(), true.into()),
        ((-1).into(), true.into()),
        ("TRUE".into(), "TRUE".into()),
    ];
    for (value, expected) in cases {
        assert_eq!(cleaned(Field::boolean(), value).await, Some(expected));
    }
    let schema = Schema::new().field("a", Field::boolean());
    let options = CleanOptions { auto_convert: false, ..CleanOptions::default() };
    assert_eq!(schema.clean_with_options(doc! {"a": "false"}, options).await.unwrap(), bson!({"a": "false"}));
}

#[tokio::test]
async fn date_type() {
    for value in [bson!(["Hello"]), bson!({"name": "Nicolás"}), "A real string".into(), 1234.into()] {
        assert_eq!(type_error(Field::date(), value).await, code("notADate"));
    }
    assert_eq!(type_error(Field::date(), date("2020-01-01T00:00:00Z")).await, None);

    let schema = Schema::new().field("a", Field::date());
    let options = CleanOptions { auto_convert: false, ..CleanOptions::default() };
    assert_eq!(schema.clean_with_options(doc! {"a": "2018-07-21T16:00:00.000Z"}, options).await.unwrap(), bson!({"a": "2018-07-21T16:00:00.000Z"}));

    assert_eq!(cleaned(Field::date(), bson!([123])).await, Some(bson!([123])));
    assert_eq!(cleaned(Field::date(), "2018-07-21T16:00:00.000Z".into()).await, Some(date("2018-07-21T16:00:00Z")));
    assert_eq!(cleaned(Field::date(), 1_532_188_800_000_i64.into()).await, Some(date("2018-07-21T16:00:00Z")));
    assert_eq!(cleaned(Field::date(), "Nicolás".into()).await, Some("Nicolás".into()));
    assert_eq!(cleaned(Field::date(), 1_532_188_800_000_000_000.0.into()).await, Some(1_532_188_800_000_000_000.0.into()));
    assert_eq!(cleaned(Field::date(), 0.into()).await, Some(date("1970-01-01T00:00:00Z")));
    assert_eq!(cleaned(Field::date(), "2020-01-01T10:00:00+03:00".into()).await, Some(date("2020-01-01T07:00:00Z")));
}

#[tokio::test]
async fn email() {
    for value in [bson!(["Hello"]), bson!({"name": "Nicolás"}), date("2020-01-01T00:00:00Z")] {
        assert_eq!(type_error(Field::email(), value).await, code("notAString"));
    }
    assert_eq!(type_error(Field::email(), "astring".into()).await, code("notAnEmail"));
    assert_eq!(type_error(Field::email(), Bson::Null).await, code("required"));
    assert_eq!(type_error(Field::email(), "".into()).await, code("required"));
    assert_eq!(type_error(Field::email().optional(), "".into()).await, None);
    assert_eq!(type_error(Field::email().optional(), Bson::Null).await, None);
    assert_eq!(type_error(Field::email(), "aemail@email.com".into()).await, None);
    assert_eq!(type_error(Field::email(), "a.b@[1.2.3.4]".into()).await, None);
    assert_eq!(type_error(Field::email(), "\"a b\"@c.co".into()).await, None);
    assert_eq!(type_error(Field::email(), "a b@c.co".into()).await, code("notAnEmail"));
    assert_eq!(type_error(Field::email(), "a@c.c".into()).await, code("notAnEmail"));
    // Falsy values other than '' pass, like in JS.
    assert_eq!(type_error(Field::email(), 0.into()).await, None);
    assert_eq!(type_error(Field::email(), 5.into()).await, code("notAString"));
    // Lowercased, not trimmed.
    assert_eq!(cleaned(Field::email(), " A@B.COM ".into()).await, Some(" a@b.com ".into()));
}

#[tokio::test]
async fn enumeration() {
    let colors = || Field::enumeration(["hello"]);
    for value in [bson!(["Hello"]), bson!({"name": "Nicolás"}), date("2020-01-01T00:00:00Z")] {
        assert_eq!(type_error(colors(), value).await, code("notAString"));
    }
    assert_eq!(type_error(colors().optional(), "".into()).await, code("notAnAllowedValue"));
    assert_eq!(type_error(colors(), "hello".into()).await, None);
    assert_eq!(type_error(colors(), "hi".into()).await, code("notAnAllowedValue"));
    assert_eq!(type_error(Field::enumeration(["", "a"]), "".into()).await, code("required"));
    assert_eq!(cleaned(Field::enumeration(["a", "b"]), 1.into()).await, Some("1".into()));
    assert_eq!(cleaned(Field::enumeration(["a", "b"]), " a ".into()).await, Some("a".into()));
}

#[tokio::test]
async fn integer() {
    for value in ["1234".into(), 12.24.into(), f64::NAN.into(), f64::INFINITY.into()] {
        assert_eq!(type_error(Field::integer(), value).await, code("notAnInteger"));
    }
    for value in [1e23.into(), 0.into(), 100.into()] {
        assert_eq!(type_error(Field::integer(), value).await, None);
    }
    assert_eq!(type_error(Field::integer().min(2.0), 1.into()).await, code("numberTooSmall"));
    // Integers don't convert strings.
    assert_eq!(cleaned(Field::integer(), "1.5".into()).await, Some("1.5".into()));
}

#[tokio::test]
async fn number() {
    for value in ["1234".into(), date("2020-01-01T00:00:00Z"), bson!([123]), f64::NAN.into(), f64::INFINITY.into()] {
        assert_eq!(type_error(Field::number(), value).await, code("notANumber"));
    }
    for value in [999_999_999_999_999_i64.into(), (10.0 / 3.0).into(), 100.into()] {
        assert_eq!(type_error(Field::number(), value).await, None);
    }
    let limited = || Field::number().min(0.0).max(10.0);
    assert_eq!(type_error(limited(), 10.into()).await, None);
    assert_eq!(type_error(limited(), (-10).into()).await, code("numberTooSmall"));
    assert_eq!(type_error(limited(), 10.1.into()).await, code("numberTooBig"));

    let cases: [(&str, Bson); 7] = [("", 0.into()), (" 12 ", 12.into()), ("0x10", 16.into()), ("1e3", 1000.into()), ("  ", 0.into()), ("1.5", 1.5.into()), ("-0", (-0.0).into())];
    for (value, expected) in cases {
        assert_eq!(cleaned(Field::number(), value.into()).await, Some(expected), "{value:?}");
    }
    assert!(cleaned(Field::number(), "abc".into()).await.unwrap().as_f64().unwrap().is_nan());
}

#[tokio::test]
async fn plain_object() {
    let nested = || Field::schema(Schema::new().field("yes", Field::string()));
    for value in ["a string".into(), date("2020-01-01T00:00:00Z"), bson!([])] {
        assert_eq!(type_error(nested(), value).await, code("notAnObject"));
    }
    // The object itself is valid; its missing field is reported as `a.yes`.
    assert_eq!(type_error(nested(), bson!({})).await, None);
    assert_eq!(cleaned(nested(), "a string".into()).await, Some("a string".into()));
    assert_eq!(cleaned(nested(), bson!({"yes": "yes", "no": "no"})).await, Some(bson!({"yes": "yes"})));
    let schema = Schema::new().field("a", nested());
    let options = CleanOptions { filter: false, ..CleanOptions::default() };
    // Without filter the object is still rebuilt from the schema's keys, like JS.
    assert_eq!(schema.clean_with_options(doc! {"a": {"yes": "yes", "no": "no"}}, options).await.unwrap(), bson!({"a": {"yes": "yes"}}));
}

#[tokio::test]
async fn string() {
    for value in [bson!(["Hello"]), bson!({"name": "Nicolás"}), date("2020-01-01T00:00:00Z")] {
        assert_eq!(type_error(Field::string(), value).await, code("notAString"));
    }
    assert_eq!(type_error(Field::string().optional(), "".into()).await, None);
    assert_eq!(type_error(Field::string(), "".into()).await, code("required"));
    assert_eq!(type_error(Field::string(), "Nicolás".into()).await, None);

    let limited = || Field::string().min(3.0).max(5.0);
    assert_eq!(type_error(limited(), "hello".into()).await, None);
    assert_eq!(type_error(limited(), "hi".into()).await, code("stringTooShort"));
    assert_eq!(type_error(limited(), "hello my friend".into()).await, code("stringTooLong"));
    // UTF-16 lengths, like JS: an emoji is 2.
    assert_eq!(type_error(Field::string().max(1.0), "😀".into()).await, code("stringTooLong"));
    assert_eq!(type_error(Field::string().max(1.0), "é".into()).await, None);

    let allowed = || Field::string().allowed_values(["hello"]);
    assert_eq!(type_error(allowed(), "hello".into()).await, None);
    assert_eq!(type_error(allowed(), "hi".into()).await, code("notAnAllowedValue"));
    // `min` comes before `allowedValues`, and `allowedValues` before `required`.
    assert_eq!(type_error(Field::string().min(3.0).allowed_values(["abcd"]), "ab".into()).await, code("stringTooShort"));
    assert_eq!(type_error(Field::string().optional().allowed_values(["x"]), "".into()).await, code("notAnAllowedValue"));

    let cases: [(Bson, &str); 7] = [
        (bson!({"x": 1}), "[object Object]"),
        (bson!([1, 2]), "1,2"),
        (bson!([[1, 2], [3]]), "1,2,3"),
        (bson!([null, 1]), ",1"),
        (true.into(), "true"),
        (1.5.into(), "1.5"),
        (date("1970-01-01T00:00:00Z"), "Thu Jan 01 1970 00:00:00 GMT+0000 (Coordinated Universal Time)"),
    ];
    for (value, expected) in cases {
        assert_eq!(cleaned(Field::string(), value).await, Some(expected.into()));
    }
}
