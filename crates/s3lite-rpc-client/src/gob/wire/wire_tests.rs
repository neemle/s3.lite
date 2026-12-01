use super::constants::{FIRST_USER_ID, MAX_MESSAGE};
use super::put_result::{list, message, put_int, put_uint, schema_for};
use super::{Decoder, Encoder, Schema, Val};
use crate::admin_types::{NetperfNodeResult, ReplicationMRF, TimeDurations};
use crate::gob::{new_decoder, new_encoder};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::HashMap;
use std::io::{self, Read};
use std::time::Duration;

fn framed(body: &[u8]) -> Vec<u8> {
    let mut wire = Vec::new();
    message(&mut wire, body);
    wire
}

fn descriptor(body: &[u8]) -> Vec<u8> {
    let mut definition = Vec::new();
    put_int(&mut definition, -FIRST_USER_ID);
    definition.extend_from_slice(body);
    framed(&definition)
}

fn native_error(wire: &[u8]) -> String {
    new_decoder(wire).decode_value::<NetperfNodeResult>().unwrap_err().to_string()
}

#[test]
fn peer_frames_distinguish_an_invalid_length_an_oversize_claim_and_a_truncated_message() {
    let mut oversize = Vec::new();
    put_uint(&mut oversize, MAX_MESSAGE + 1);
    assert_eq!(native_error(&oversize), "gob: message too large");
    assert_eq!(native_error(&[0xf7]), "gob: bad message length");
    assert_eq!(native_error(&[0xfe, 1]), "unexpected EOF");
    assert_eq!(native_error(&[3, 4, 0]), "unexpected EOF");

    struct FailedRead;
    impl Read for FailedRead {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Err(io::ErrorKind::ConnectionReset.into())
        }
    }
    let error = new_decoder(FailedRead).decode_value::<NetperfNodeResult>().unwrap_err();
    assert_eq!(error.downcast_ref::<io::Error>().unwrap().kind(), io::ErrorKind::ConnectionReset);
}

#[test]
fn framed_peer_values_decode_the_basic_types_used_in_report_fields() {
    let mut boolean = Vec::new();
    put_int(&mut boolean, 1);
    put_uint(&mut boolean, 0);
    put_uint(&mut boolean, 1);
    let mut float = Vec::new();
    put_int(&mut float, 4);
    put_uint(&mut float, 0);
    put_uint(&mut float, 1.25_f64.to_bits().swap_bytes());
    assert_eq!(Decoder::new().decode(&mut framed(&boolean).as_slice()).unwrap(), Val::Bool(true));
    assert_eq!(Decoder::new().decode(&mut framed(&float).as_slice()).unwrap(), Val::Float(1.25));

    boolean.truncate(2);
    float.truncate(2);
    assert_eq!(native_error(&framed(&boolean)), "unexpected EOF");
    assert_eq!(native_error(&framed(&float)), "unexpected EOF");
    assert_eq!(native_error(&framed(&[0x80])), "gob: encoded unsigned integer out of range");
}

#[test]
fn truncated_singleton_values_fail_at_the_missing_scalar_bytes() {
    let cases = [
        ("signed integer with an incomplete two-byte value", 2, &[0xfe, 1][..]),
        ("unsigned integer without a value", 3, &[]),
        ("bytes without a length", 5, &[]),
        ("string shorter than its length", 6, &[3, b'a']),
    ];
    for (name, type_id, payload) in cases {
        let mut value = Vec::new();
        put_int(&mut value, type_id);
        put_uint(&mut value, 0); // Singleton header.
        value.extend_from_slice(payload);
        assert_eq!(native_error(&framed(&value)), "unexpected EOF", "{name}");
    }
}

#[test]
fn a_peer_must_describe_the_type_and_include_the_singleton_header() {
    let mut missing_type = Vec::new();
    put_int(&mut missing_type, FIRST_USER_ID);
    assert_eq!(native_error(&framed(&missing_type)), "unexpected EOF");
    put_uint(&mut missing_type, 0);
    assert_eq!(native_error(&framed(&missing_type)), format!("gob: unknown type id {FIRST_USER_ID}"));
    assert_eq!(native_error(&framed(&[])), "unexpected EOF");
}

#[test]
fn type_declarations_report_unsupported_unknown_and_truncated_members() {
    // A declaration's first delta selects array, slice, struct, or map.
    assert_eq!(native_error(&descriptor(&[1, 0])), "gob: unsupported type definition");
    assert_eq!(native_error(&descriptor(&[0])), "gob: empty type definition");
    assert_eq!(native_error(&descriptor(&[2, 3])), "gob: bad sliceType");
    assert_eq!(native_error(&descriptor(&[3, 3])), "gob: bad structType");
    assert_eq!(native_error(&descriptor(&[4, 4])), "gob: bad mapType");
    assert_eq!(native_error(&descriptor(&[2, 1, 3])), "gob: bad CommonType");

    // A missing CommonType name byte, a slice element id, and map key or value ids.
    let missing_member = [
        ("common type name", &[2, 1, 1, 3, b'a'][..]),
        ("map common type name", &[4, 1, 1, 3, b'a']),
        ("struct common type name", &[3, 1, 1, 3, b'a']),
        ("common type id", &[2, 1, 2]),
        ("slice element", &[2, 2]),
        ("map key", &[4, 2]),
        ("map value", &[4, 3]),
        ("struct field count", &[3, 2]),
        ("field name", &[3, 2, 1, 1, 1]),
        ("field type", &[3, 2, 1, 2]),
        ("declaration end", &[2]),
    ];
    for (field, bytes) in missing_member {
        assert_eq!(native_error(&descriptor(bytes)), "unexpected EOF", "{field}");
    }
}

#[test]
fn structured_reports_reject_a_field_outside_the_declared_type() {
    let schema = schema_for("NetperfNodeResult").unwrap();
    let report = Encoder::new().encode(&schema, &json!({"endpoint": "peer.example"}));
    let mut stream = report.as_slice();
    let definition = super::put_result::read_message(&mut stream).unwrap();
    let mut bad_report = framed(&definition);
    let mut value = Vec::new();
    put_int(&mut value, FIRST_USER_ID);
    put_uint(&mut value, 5);
    put_uint(&mut value, 0);
    message(&mut bad_report, &value);
    assert_eq!(native_error(&bad_report), "gob: bad field number 4");
}

#[test]
fn a_structured_report_cannot_end_in_its_endpoint_field() {
    let schema = schema_for("NetperfNodeResult").unwrap();
    let wire = Encoder::new().encode(&schema, &json!({"endpoint": "peer.example"}));
    let mut stream = wire.as_slice();
    let definition = super::put_result::read_message(&mut stream).unwrap();
    let mut short = framed(&definition);
    let mut report = Vec::new();
    put_int(&mut report, FIRST_USER_ID);
    put_uint(&mut report, 1); // Endpoint field delta. The string itself never arrived.
    message(&mut short, &report);
    assert_eq!(native_error(&short), "unexpected EOF");
}

#[test]
fn a_truncated_latency_series_must_still_supply_its_sample_count() {
    let wire = Encoder::new().encode(&list(Schema::Int), &json!([1200]));
    let mut stream = wire.as_slice();
    let definition = super::put_result::read_message(&mut stream).unwrap();
    let mut short = framed(&definition);
    let mut series = Vec::new();
    put_int(&mut series, FIRST_USER_ID);
    put_uint(&mut series, 0); // Singleton header ends before the sample count.
    message(&mut short, &series);
    assert_eq!(native_error(&short), "unexpected EOF");
}

#[test]
fn decoding_stops_at_the_nesting_limit_for_a_peer_value() {
    let mut schema = Schema::Int;
    let mut value = json!(42);
    for _ in 0..33 {
        schema = list(schema);
        value = json!([value]);
    }
    let wire = Encoder::new().encode(&schema, &value);
    assert_eq!(native_error(&wire), "gob: type too deep");
}

// These fields are the wire names used by the service-core speed test reply.
#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
struct SpeedTestResult {
    #[serde(rename = "Endpoint")]
    endpoint: String,
    #[serde(rename = "Uploads")]
    uploads: u64,
    #[serde(rename = "UploadTimes")]
    upload_times: TimeDurations,
    #[serde(rename = "DownloadTTFB")]
    download_ttfb: TimeDurations,
}

#[test]
fn object_speed_reports_preserve_nanosecond_samples_and_an_empty_latency_series() {
    let report = SpeedTestResult {
        endpoint: "https://archive.example".into(),
        uploads: 4,
        upload_times: vec![Duration::from_nanos(800), Duration::from_nanos(15300)].into(),
        download_ttfb: TimeDurations::default(),
    };
    let mut wire = Vec::new();
    new_encoder(&mut wire).encode_value(&report).unwrap();
    assert_eq!(new_decoder(wire.as_slice()).decode_value::<SpeedTestResult>().unwrap(), report);
}

#[test]
fn signed_peer_counts_and_unsigned_latency_samples_are_converted_to_the_rust_report() {
    let schema = Schema::Struct("SpeedReport", vec![
        ("Uploads", "uploads", Schema::Int),
        ("UploadTimes", "times", list(Schema::Uint)),
    ]);
    let wire = Encoder::new().encode(&schema, &json!({"uploads": 7, "times": [1200]}));
    let report = new_decoder(wire.as_slice()).decode_value::<SpeedTestResult>().unwrap();
    assert_eq!(report.uploads, 7);
    assert_eq!(report.upload_times.0, [Duration::from_nanos(1200)]);
    assert!(report.download_ttfb.is_empty());
}

#[test]
fn absent_report_members_default_and_an_out_of_range_retry_count_is_an_error() {
    let unexpected = Encoder::new().encode(&Schema::Str, &json!("no diagnostic result"));
    let netperf = new_decoder(unexpected.as_slice()).decode_value::<NetperfNodeResult>().unwrap();
    assert_eq!(netperf, NetperfNodeResult::default());
    let profile = new_decoder(unexpected.as_slice()).decode_value::<HashMap<String, Vec<u8>>>().unwrap();
    assert!(profile.is_empty());

    let schema = schema_for("ReplicationMRF").unwrap();
    let out_of_range = i64::from(i32::MAX) + 1;
    let wire = Encoder::new().encode(&schema, &json!({"bucket": "archive", "retryCount": out_of_range}));
    let error = new_decoder(wire.as_slice()).decode_value::<ReplicationMRF>().unwrap_err();
    assert!(error.to_string().contains("gob: decode: invalid value: integer"));
    assert!(error.to_string().contains("expected i32"));
}

#[test]
fn serialization_failure_of_a_known_report_type_is_reported_before_any_wire_output() {
    struct NetperfNodeResult;
    impl Serialize for NetperfNodeResult {
        fn serialize<S: serde::Serializer>(&self, _: S) -> Result<S::Ok, S::Error> {
            Err(serde::ser::Error::custom("benchmark report unavailable"))
        }
    }
    let mut wire = Vec::new();
    let error = new_encoder(&mut wire).encode_value(&NetperfNodeResult).unwrap_err();
    assert_eq!(error.to_string(), "gob: encode: benchmark report unavailable");
    assert!(wire.is_empty());
}
