use super::{Record, new_record};
use crate::internal::s3select::{csv, sql};
use serde_json::json;
use sql::Record as _;

#[test]
fn json_records_project_sql_values_and_keep_null_distinct_from_missing() {
    let mut record: Box<dyn sql::Record> = Box::new(new_record(sql::SELECT_FMT_JSON));
    let when = sql::parse_sql_timestamp("2020-01-02T03:04:05Z").unwrap();
    let array = sql::from_array(vec![
        *sql::from_string("text"),
        *sql::from_int(7),
        *sql::from_float(f64::NAN),
        *sql::from_bytes(b"plain".to_vec()),
    ]);
    for (column, value) in [
        ("active", sql::from_bool(true)),
        ("count", sql::from_int(12)),
        ("fraction", sql::from_float(1.25)),
        ("overflow", sql::from_float(f64::INFINITY)),
        ("when", sql::from_timestamp(when)),
        ("*", sql::from_string("selected")),
        ("nil", sql::from_null()),
        ("absent", sql::from_missing()),
        ("payload", sql::from_bytes(br#"{"source":"archive"}"#.to_vec())),
        ("list", sql::from_bytes(b"[1,2]".to_vec())),
        ("name", sql::from_bytes(b"paper".to_vec())),
        ("label", sql::from_bytes(b"[pending]".to_vec())),
        ("mixed", array),
    ] {
        record = record.set(column, value);
    }

    assert!(matches!(record.fields(), sql::Fields::Object(kvs) if kvs.0.len() == 12));
    assert_eq!(record.json_kvs().unwrap().0[0].key, "active");
    let mut out = Vec::new();
    record.write_json(&mut out);
    assert!(out.ends_with(b"\n"));
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&out).unwrap(),
        json!({
            "active": true, "count": 12, "fraction": 1.25, "overflow": null,
            "when": "2020-01-02T03:04:05Z", "__ALL__": "selected", "nil": null,
            "payload": {"source": "archive"}, "list": [1, 2],
            "name": "paper", "label": "[pending]", "mixed": ["text", 7, null, null],
        })
    );
}

#[test]
fn json_record_reuses_the_destination_and_copies_values_before_reset() {
    let source = Box::new(new_record(sql::SELECT_FMT_JSON)).set("row", sql::from_int(83));
    let previous = Box::new(new_record(sql::SELECT_FMT_JSON)).set("previous", sql::from_int(1));
    let mut reused = source.duplicate(Some(previous));
    assert_eq!(reused.json_kvs().unwrap().0.len(), 1);
    assert_eq!(reused.json_kvs().unwrap().0[0].key, "row");
    reused.reset();
    assert!(reused.json_kvs().unwrap().0.is_empty());
    assert_eq!(source.json_kvs().unwrap().0[0].value, 83);

    for destination in [None, Some(Box::new(csv::Record::default()) as Box<dyn sql::Record>)] {
        let snapshot = source.duplicate(destination).into_any().downcast::<Record>().unwrap();
        assert_eq!(snapshot.kvs.0[0].key, "row");
        assert_eq!(snapshot.kvs.0[0].value, 83);
        assert!(snapshot.json_kvs().is_none(), "a new output record has no input format");
    }
}

#[test]
fn json_to_csv_formats_values_and_leaves_output_intact_when_a_nested_object_is_selected() {
    let mut row: Box<dyn sql::Record> = Box::new(new_record(sql::SELECT_FMT_JSON));
    for (name, value) in [
        ("bool", sql::from_bool(true)),
        ("integer", sql::from_int(12)),
        ("decimal", sql::from_float(1.25)),
        ("small", sql::from_float(1e-7)),
        ("large", sql::from_float(1e21)),
        ("empty", sql::from_null()),
        ("array", sql::from_bytes(br#"["a",2]"#.to_vec())),
        ("text", sql::from_string("a;'b")),
    ] {
        row = row.set(name, value);
    }
    let options = sql::WriteCSVOpts {
        field_delimiter: ';',
        quote: '\'',
        quote_escape: '\'',
        always_quote: true,
    };
    let mut out = Vec::new();
    row.write_csv(&mut out, options.clone()).unwrap();
    assert_eq!(out, b"'true';'12';'1.25';'1e-7';'1e+21';'';'[\"a\",2]';'a;''b'\n");

    row = row.set("nested", sql::from_bytes(br#"{"part":1}"#.to_vec()));
    let before = out.clone();
    let error = row.write_csv(&mut out, options).unwrap_err();
    assert_eq!(error.to_string(), "Cannot marshal unhandled type: jstream.KVS");
    assert_eq!(out, before);
}
