//! The serialize-javascript parser and writer against output of the real JS serializer
//! (fixtures/serialize-javascript.json, from generate-fixtures.ts).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::HashMap;
use std::process::Stdio;

use orionrs_echoes::js::{parse, serialize};
use orionrs_echoes::orionrs_pulse::bson::{
    Binary, Bson, DateTime, Regex, bson, oid::ObjectId, spec::BinarySubtype,
};
use tokio::io::AsyncWriteExt;

fn fixtures() -> HashMap<String, String> {
    let path = format!("{}/tests/fixtures/serialize-javascript.json", env!("CARGO_MANIFEST_DIR"));
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn date(iso: &str) -> Bson {
    Bson::DateTime(DateTime::parse_rfc3339_str(iso).unwrap())
}

fn regex(pattern: &str, options: &str) -> Bson {
    Bson::RegularExpression(Regex { pattern: pattern.to_string(), options: options.to_string() })
}

fn expected() -> Vec<(&'static str, Bson)> {
    vec![
        (
            "object",
            bson!({"name": "Pulse", "count": 3, "ok": true, "nothing": null, "nested": {"list": [1, "two", false]}}),
        ),
        (
            "strings",
            bson!({
                "html": "</script><b>&</b>",
                "quotes": "say \"hi\" \\ back",
                "whitespace": "line\nbreak\ttab\r\u{1}\u{1f}",
                "unicode": "ñandú 漢字 😀 \u{2028}\u{2029}",
            }),
        ),
        (
            "numbers",
            bson!({
                "integer": 42,
                "negative": -7,
                "float": 1.5,
                "tiny": 1e-7,
                "small": 0.000_001,
                "huge": 1e21,
                "big": 123_456_789_012_345_680_000.0,
                "long": 9_007_199_254_740_991_i64,
                "sum": 0.300_000_000_000_000_04,
                "infinity": f64::INFINITY,
                "negativeInfinity": f64::NEG_INFINITY,
                "notANumber": null,
            }),
        ),
        (
            "dates",
            bson!({
                "at": date("2026-08-04T12:00:00.123Z"),
                "list": [date("1970-01-01T00:00:00.000Z"), Bson::DateTime(DateTime::from_millis(-1))],
            }),
        ),
        (
            "regexps",
            bson!({"flags": regex("echoes", "giu"), "slash": regex("a\\/b<c>", ""), "plain": regex("x", "")}),
        ),
        ("undefinedValues", bson!({"missing": Bson::Undefined, "list": [1, null, 3]})),
        ("map", bson!({"a": 1, "b": Bson::DateTime(DateTime::from_millis(1000))})),
        ("objectKeyMap", bson!([[{"key": 1}, "value"]])),
        ("set", bson!([1, "two", null])),
        ("url", bson!({"url": "https://orionjs.com/docs?x=1&y=%3C/"})),
        ("bigint", bson!({"small": 42_i64, "huge": "123456789012345678901234567890"})),
        ("sparse", bson!({"sparse": ["first", null, null, null]})),
        (
            "binary",
            bson!({"buffer": {"type": "Buffer", "data": [0, 127, 255]}, "typed": {"0": 1, "1": 65535}}),
        ),
        ("model", bson!({"model": {"_id": "m1", "status": "ready"}})),
        ("topLevelUndefined", Bson::Undefined),
        ("topLevelString", Bson::String("hello </world>".to_string())),
        ("topLevelNumber", Bson::Double(-12.5)),
        ("topLevelNull", Bson::Null),
        ("emptyContainers", bson!({"object": {}, "array": []})),
    ]
}

#[test]
fn parses_the_output_of_serialize_javascript() {
    let fixtures = fixtures();
    for (name, expected) in expected() {
        let parsed = parse(&fixtures[name]).unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(parsed, expected, "{name}");
    }
    assert_eq!(fixtures.len(), expected().len(), "every fixture is checked");
}

#[test]
fn writes_what_serialize_javascript_writes() {
    let fixtures = fixtures();
    let lossless = [
        "object",
        "strings",
        "numbers",
        "dates",
        "regexps",
        "binary",
        "model",
        "topLevelUndefined",
        "topLevelString",
        "topLevelNumber",
        "topLevelNull",
        "emptyContainers",
    ];
    for name in lossless {
        let mut parsed = parse(&fixtures[name]).unwrap();
        if name == "numbers" {
            // JSON.stringify writes NaN as null, so it doesn't survive the trip.
            parsed.as_document_mut().unwrap().insert("notANumber", Bson::Double(f64::NAN));
        }
        assert_eq!(serialize(&parsed), fixtures[name], "{name}");
    }
    assert_eq!(
        serialize(&bson!({"a": Bson::Undefined, "b": [Bson::Undefined]})),
        "{\"a\":undefined,\"b\":[undefined]}"
    );
}

#[test]
fn rejects_what_is_not_data() {
    for input in ["function () {}", "{\"a\":1", "new Date(\"nope\")", "[1,]", "{} {}", "\"unterminated"] {
        assert!(parse(input).is_err(), "{input}");
    }
}

/// The JS echoes client reads what Rust writes exactly as what JS writes.
#[tokio::test]
async fn js_reads_what_rust_writes() {
    let id = ObjectId::parse_str("65f1c0ffee0000000000abcd").unwrap();
    let values = vec![
        bson!({
            "string": "</script> \"quoted\" \u{2028} 😀",
            "numbers": [1, -2, 1.5, 1e21, 1e-7, f64::INFINITY, 9_007_199_254_740_991_i64],
            "date": Bson::DateTime(DateTime::from_millis(1_785_844_800_123)),
            "regex": regex("^a.b$", "gi"),
            "id": id,
            "binary": Binary { subtype: BinarySubtype::Generic, bytes: vec![1, 2, 3] },
            "nested": {"empty": {}, "list": [], "undefined": Bson::Undefined, "null": null},
        }),
        Bson::Undefined,
        bson!("top level </string>"),
    ];
    let script = format!("{}/tests/js/roundtrip.ts", env!("CARGO_MANIFEST_DIR"));
    let mut child = tokio::process::Command::new("bun")
        .arg(script)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("bun");
    let input: Vec<String> = values.iter().map(serialize).collect();
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(serde_json::to_string(&input).unwrap().as_bytes()).await.unwrap();
    drop(stdin);
    let output = child.wait_with_output().await.unwrap();
    assert!(output.status.success());
    let reserialized: Vec<String> = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(reserialized, input);
}

#[test]
fn bounds_nesting_and_sparse_arrays() {
    let nested = |depth: usize| format!("{}{}", "[".repeat(depth), "]".repeat(depth));
    assert!(parse(&nested(200)).is_ok());
    let error = parse(&nested(100_000)).unwrap_err();
    assert!(error.to_string().contains("nested deeper"), "{error}");
    let objects = format!("{}1{}", "{\"a\":".repeat(300), "}".repeat(300));
    assert!(parse(&objects).is_err());

    let sparse = |length: u64| format!("Array.prototype.slice.call({{\"0\":1,\"length\":{length}}})");
    assert_eq!(parse(&sparse(3)).unwrap(), bson!([1, null, null]));
    assert!(parse(&sparse(1_000_000_000)).unwrap_err().to_string().contains("sparse arrays"));
    assert!(parse(&sparse(u64::MAX)).is_err());
    let many = format!("[{}]", vec![sparse(60_000); 2].join(","));
    assert!(parse(&many).is_err(), "the limit is for the whole value");
}

#[test]
fn escapes_regex_options() {
    assert_eq!(serialize(&regex("a", "g\")</")), r#"new RegExp("a", "g\")\u003C\u002F")"#);
}
