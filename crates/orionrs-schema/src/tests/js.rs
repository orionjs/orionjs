//! The JS conversions, against what Node 22 prints (run with `TZ=UTC`).

use bson::{Bson, bson};
use serde_json::json;

use crate::{date, js};

#[test]
fn number_to_string() {
    let cases = [
        (1e21, "1e+21"),
        (1e-7, "1e-7"),
        (0.1 + 0.2, "0.30000000000000004"),
        (123_456_789_012_345_680_000.0, "123456789012345680000"),
        (-0.0, "0"),
        (1.5e300, "1.5e+300"),
        (9_007_199_254_740_992.0, "9007199254740992"),
        (5e-324, "5e-324"),
        (100.0, "100"),
        (1e20, "100000000000000000000"),
        (1.23e-5, "0.0000123"),
        (0.000_001, "0.000001"),
        (-1.5e-10, "-1.5e-10"),
        (f64::MAX, "1.7976931348623157e+308"),
        (123e-20, "1.23e-18"),
        (f64::NAN, "NaN"),
        (f64::NEG_INFINITY, "-Infinity"),
    ];
    for (value, expected) in cases {
        assert_eq!(js::number_to_string(value), expected);
    }
}

#[test]
fn string_to_number() {
    let cases = [
        ("", 0.0),
        (" ", 0.0),
        ("12", 12.0),
        (" 12 ", 12.0),
        ("0x10", 16.0),
        ("0o17", 15.0),
        ("0b11", 3.0),
        ("1e3", 1000.0),
        (".5", 0.5),
        ("5.", 5.0),
        ("+5", 5.0),
        ("Infinity", f64::INFINITY),
        ("-Infinity", f64::NEG_INFINITY),
        ("\u{a0}12\n", 12.0),
        ("0X1f", 31.0),
        ("00012", 12.0),
        ("1.7976931348623159e308", f64::INFINITY),
        ("\u{feff}3", 3.0),
        ("+.5e-1", 0.05),
        ("1e+3", 1000.0),
    ];
    for (value, expected) in cases {
        assert_eq!(js::string_to_number(value).to_bits(), expected.to_bits(), "{value:?}");
    }
    assert!(js::string_to_number("-0").is_sign_negative());
    for value in ["-0x10", "infinity", "1_000", "1e", "e1", "0x", "--1", ".", "+", "0x1F.5", "inf", "NaN", "\u{85}1"] {
        assert!(js::string_to_number(value).is_nan(), "{value:?}");
    }
}

#[test]
fn parse_date() {
    let cases = [
        ("2020-01-01", Some("2020-01-01T00:00:00.000Z")),
        ("2020-01", Some("2020-01-01T00:00:00.000Z")),
        ("2020", Some("2020-01-01T00:00:00.000Z")),
        ("2020-01-01T10:00", Some("2020-01-01T10:00:00.000Z")),
        ("2020-01-01T10:00:00", Some("2020-01-01T10:00:00.000Z")),
        ("2020-01-01 10:00:00", Some("2020-01-01T10:00:00.000Z")),
        ("2020-01-01T10:00:00.123456Z", Some("2020-01-01T10:00:00.123Z")),
        ("2020-01-01t10:00:00z", Some("2020-01-01T10:00:00.000Z")),
        ("2020-01-01T10:00:00+0300", Some("2020-01-01T07:00:00.000Z")),
        ("2020-01-01T10:00:00-03:30", Some("2020-01-01T13:30:00.000Z")),
        ("2020-01-01T24:00:00Z", Some("2020-01-02T00:00:00.000Z")),
        ("+002020-01-01T00:00:00Z", Some("2020-01-01T00:00:00.000Z")),
        ("-000001-01-01T00:00:00Z", Some("-000001-01-01T00:00:00.000Z")),
        ("  2020-01-01  ", Some("2020-01-01T00:00:00.000Z")),
        ("2020-02-30", Some("2020-03-01T00:00:00.000Z")),
        ("2020-04-31", Some("2020-05-01T00:00:00.000Z")),
        ("2020-01-01T10:00:00.1Z", Some("2020-01-01T10:00:00.100Z")),
        ("2020-01-01T10Z", None),
        ("2020-13-01", None),
        ("abc", None),
        ("", None),
        ("2020-01-01T10:00:00.Z", None),
        ("2020-01-01T10:00:60Z", None),
        ("2020-01-01T10:00:00+03", None),
        ("-000000-01-01T00:00:00Z", None),
        ("2020-01-01T25:00:00Z", None),
    ];
    for (value, expected) in cases {
        let parsed = date::parse(value).map(|date| date::to_iso(date.timestamp_millis()));
        assert_eq!(parsed.as_deref(), expected, "{value:?}");
    }
    assert_eq!(date::from_number(1.7).unwrap().timestamp_millis(), 1);
    assert_eq!(date::from_number(-1.7).unwrap().timestamp_millis(), -1);
    assert_eq!(date::from_number(8.64e15).unwrap().timestamp_millis(), 8_640_000_000_000_000);
    assert!(date::from_number(8.64e15 + 1.0).is_none());
}

#[test]
fn date_to_string() {
    let string = |millis: i64| js::to_string(&Bson::DateTime(bson::DateTime::from_millis(millis)));
    assert_eq!(string(0), "Thu Jan 01 1970 00:00:00 GMT+0000 (Coordinated Universal Time)");
    assert_eq!(string(-100_000_000_000_000), "Thu Feb 15 -1199 14:13:20 GMT+0000 (Coordinated Universal Time)");
    assert_eq!(string(170_000_000_000_000), "Mon Jan 31 7357 14:13:20 GMT+0000 (Coordinated Universal Time)");
}

#[test]
fn trim_like_js() {
    assert_eq!(js::trim("\u{feff}\u{a0} x \u{3000}\n"), "x");
    // NEL isn't JS white space.
    assert_eq!(js::trim("\u{85}x"), "\u{85}x");
}

#[test]
fn numbers_like_the_node_driver() {
    let cases = [
        (0.0, Bson::Int32(0)),
        (2_147_483_647.0, Bson::Int32(i32::MAX)),
        (-2_147_483_648.0, Bson::Int32(i32::MIN)),
        (2_147_483_648.0, Bson::Double(2_147_483_648.0)),
        (1.5, Bson::Double(1.5)),
        (f64::INFINITY, Bson::Double(f64::INFINITY)),
    ];
    for (value, expected) in cases {
        assert_eq!(js::number(value), expected);
    }
    assert!(matches!(js::number(-0.0), Bson::Double(zero) if zero.is_sign_negative()));
}

#[test]
fn json_like_json_parse_and_stringify() {
    let value = crate::from_json(json!({"b": 1, "1": 2.0, "c": 2.5, "d": 3_000_000_000_u64, "e": [1, {"$date": "x"}]}));
    assert_eq!(value, bson!({"1": 2, "b": 1, "c": 2.5, "d": 3_000_000_000.0, "e": [1, {"$date": "x"}]}));
    let value = bson!({"a": bson::DateTime::from_millis(0), "b": f64::NAN, "c": Bson::Undefined, "d": 1e10, "e": [Bson::Undefined]});
    assert_eq!(crate::to_json(&value), json!({"a": "1970-01-01T00:00:00.000Z", "b": null, "d": 10_000_000_000_i64, "e": [null]}));
}
