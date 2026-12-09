//! The text is what `serialize(&to_js_bson(value))` writes, for every kind of value, and
//! `to_js_bson` is `bson::to_bson` but for the dates of `orionrs_mongo::date`.

use std::collections::BTreeMap;

use orionrs_pulse::bson::oid::ObjectId;
use orionrs_pulse::bson::spec::BinarySubtype;
use orionrs_pulse::bson::{self, Binary, Bson, DateTime, Decimal128, RawDocumentBuf, Regex, Timestamp, doc};
use serde::Serialize;

use super::to_js_string;
use orionrs_mongo::date::to_bson_with_dates as to_js_bson;

use crate::js::serialize;

/// Like `orionrs_mongo::date`: an ISO string in its newtype for a human readable serializer.
#[expect(clippy::trivially_copy_pass_by_ref, reason = "serde's serialize_with passes a reference")]
fn iso_when_human_readable<S: serde::Serializer>(date: &DateTime, serializer: S) -> Result<S::Ok, S::Error> {
    if serializer.is_human_readable() {
        let iso = crate::js::to_iso_string(date.timestamp_millis());
        return serializer.serialize_newtype_struct("$__orionrs_date", &iso);
    }
    date.serialize(serializer)
}

/// The text is `serialize` of the `Bson`, which it returns.
#[track_caller]
fn assert_writes<T: Serialize>(value: &T) -> Bson {
    let bson = to_js_bson(value).unwrap();
    assert_eq!(to_js_string(value).unwrap(), serialize(&bson));
    bson
}

/// Equal, with `NaN` equal to itself.
#[track_caller]
fn assert_same_bson(actual: &Bson, expected: &Bson) {
    assert_eq!(format!("{actual:?}"), format!("{expected:?}"));
}

#[track_caller]
fn assert_same<T: Serialize>(value: &T) {
    assert_same_bson(&assert_writes(value), &bson::to_bson(value).unwrap());
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Website {
    #[serde(rename = "_id")]
    id: ObjectId,
    name: String,
    created_at: DateTime,
    #[serde(serialize_with = "iso_when_human_readable")]
    updated_at: DateTime,
    domains: Option<Vec<String>>,
    owner: Option<String>,
    weight: f64,
    count: u32,
    big: i64,
    tags: BTreeMap<String, Vec<i32>>,
    raw: Bson,
    kind: Kind,
    shape: Shape,
    pair: (u8, String),
    unit: (),
    nothing: Option<()>,
}

#[derive(Serialize)]
enum Kind {
    Store,
}

#[derive(Serialize)]
enum Shape {
    Circle { radius: f32 },
}

#[derive(Serialize)]
struct Wrapper(String);

#[derive(Serialize)]
enum Event {
    Named(String),
    Point(i32, i32),
}

#[test]
fn writes_what_serialize_of_to_bson_writes() {
    let id = ObjectId::parse_str("65a1b2c3d4e5f60718293a4b").unwrap();
    let date = DateTime::from_millis(1_785_844_800_123);
    let website = Website {
        id,
        name: "Ana </script> \u{2028} \"quoted\" \\ \n\t \u{1}".into(),
        created_at: date,
        updated_at: date,
        domains: None,
        owner: Some("ana".into()),
        weight: 1.5,
        count: 3,
        big: 9_007_199_254_740_993,
        tags: BTreeMap::from([("a".into(), vec![1, -2]), ("b/c".into(), vec![])]),
        raw: Bson::Document(doc! {
            "undefined": Bson::Undefined,
            "null": Bson::Null,
            "date": date,
            "id": id,
            "regex": Regex { pattern: "a/b".into(), options: "i".into() },
            "decimal": Decimal128::from_bytes([1; 16]),
            "timestamp": Timestamp { time: 1, increment: 2 },
            "binary": Binary { subtype: BinarySubtype::Generic, bytes: vec![1, 2, 3] },
            "float": 3.0,
            "nan": f64::NAN,
            "infinity": f64::INFINITY,
            "query": {"$set": {"a": 1}, "b": 2},
            "nested": [1, {"x": Bson::Undefined}, [date]],
        }),
        kind: Kind::Store,
        shape: Shape::Circle { radius: 0.5 },
        pair: (7, "x".into()),
        unit: (),
        nothing: None,
    };
    let mut expected = bson::to_bson(&website).unwrap();
    assert_eq!(expected.as_document().unwrap().get_str("updatedAt"), Ok("2026-08-04T12:00:00.123Z"));
    expected.as_document_mut().unwrap().insert("updatedAt", date);
    assert_same_bson(&assert_writes(&website), &expected);
    assert_same(&vec![Some(1.0), None, Some(-0.0)]);
    assert_same(&Wrapper("w".into()));
    assert_same(&[Event::Named("n".into()), Event::Point(1, 2)]);
    assert_same(&BTreeMap::<String, i32>::new());
    assert_same(&Bson::Undefined);
    assert_same(&"plain");
    assert_same(&u64::MAX.to_string());
    assert_same(&serde_json::json!({"a": [1, 2.5, null, true], "b": {"c": "d"}}));
    assert_same(&bson::Uuid::parse_str("00112233-4455-6677-8899-aabbccddeeff").unwrap());
    let raw = RawDocumentBuf::from_document(&doc! {"date": date, "list": [1, "two"], "id": id}).unwrap();
    assert_same(&raw);
}

#[derive(Serialize)]
struct Dated(#[serde(serialize_with = "iso_when_human_readable")] DateTime);

#[derive(Serialize)]
enum Change {
    At(Dated),
    Set {
        #[serde(rename = "$set")]
        set: BTreeMap<String, Dated>,
    },
}

/// The ISO string of an `orionrs_mongo::date` is a date wherever it is; JSON keeps the string.
#[test]
fn writes_mongo_dates_as_dates() {
    let date = DateTime::from_millis(1_785_844_800_123);
    let dated = || Dated(date);
    assert_eq!(assert_writes(&dated()), Bson::DateTime(date));
    assert_eq!(to_js_string(&dated()).unwrap(), r#"new Date("2026-08-04T12:00:00.123Z")"#);
    assert_eq!(serde_json::to_string(&dated()).unwrap(), r#""2026-08-04T12:00:00.123Z""#);
    assert_eq!(assert_writes(&vec![Some(dated()), None]), Bson::Array(vec![Bson::DateTime(date), Bson::Null]));
    assert_eq!(assert_writes(&Change::At(dated())), Bson::Document(doc! {"At": date}));
    // A document `bson` reads as Extended JSON, written from its `Bson`.
    let set = Change::Set { set: BTreeMap::from([("startsAt".into(), dated())]) };
    assert_eq!(assert_writes(&set), Bson::Document(doc! {"Set": {"$set": {"startsAt": date}}}));
    let map = BTreeMap::from([("$date".to_string(), dated())]);
    assert_eq!(assert_writes(&map), Bson::Document(doc! {"$date": date}));
}

#[test]
fn refuses_what_to_bson_refuses() {
    assert!(bson::to_bson(&u64::MAX).is_err());
    assert!(to_js_string(&u64::MAX).is_err());
    let map = BTreeMap::from([(1, "a")]);
    assert!(bson::to_bson(&map).is_err());
    assert!(to_js_string(&map).is_err());
    assert!(to_js_bson(&map).is_err());
    assert!(to_js_bson(&u64::MAX).is_err());
}
