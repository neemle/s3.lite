//! The batch job vocabulary (validation, wildcard matching, durations and sizes of a job description), the erasure
//! errors, the last minute latency and the wrong-length arrays of the tuple encoded types.
use anyhow::anyhow;
use crate::cmd::object_api_datatypes::{BackendType, GetObjectAttributesResponse};
use crate::cmd::object_api_datatypes_gen::{backend_type_marshal_msg, backend_type_unmarshal_msg};
use crate::cmd::storage_datatypes::{DiskInfo, FileInfo, FileInfoVersions, VolInfo};
use crate::cmd::storage_datatypes_gen::vols_info_unmarshal_msg;
use crate::domain::types::batch_job_common_types::{
    BatchJobKV, BatchJobRetry, BatchJobSize, BatchJobSizeFilter, BatchJobSnowball, BatchJobYamlErr,
};
use crate::domain::types::erasure_errors::ErasureError;
use crate::domain::types::last_minute::{AccElem, LastMinuteHistogram, LastMinuteLatency};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_msgp as msgp;
use std::time::Duration;

// ---- batch jobs ----

fn yaml_error(error: anyhow::Error) -> BatchJobYamlErr {
    error.downcast::<BatchJobYamlErr>().expect("a job description error")
}

#[test]
fn a_job_description_error_tells_the_line_and_the_column() {
    let error = BatchJobYamlErr { line: 3, col: 14, msg: "key can't be empty".into() };
    assert_eq!(error.to_string(), "key can't be empty\n Hint: error near line: 3, col: 14");
}

#[test]
fn a_key_value_filter_needs_a_key_and_matches_by_key_and_wildcard_value() {
    let positioned = BatchJobKV { line: 7, col: 2, ..Default::default() };
    let error = yaml_error(positioned.ensure_valid().unwrap_err());
    assert_eq!((error.line, error.col, error.msg.as_str()), (7, 2, "key can't be empty"));
    assert!(BatchJobKV { key: "k".into(), ..Default::default() }.ensure_valid().is_ok());

    assert!(BatchJobKV::default().empty());
    assert!(!BatchJobKV { key: "k".into(), ..Default::default() }.empty());
    assert!(!BatchJobKV { value: "v".into(), ..Default::default() }.empty());

    let filter = BatchJobKV { key: "Content-Type".into(), value: "text/*".into(), ..Default::default() };
    let metadata = |key: &str, value: &str| BatchJobKV { key: key.into(), value: value.into(), ..Default::default() };
    assert!(filter.match_(&metadata("content-type", "text/plain")), "the key is compared without case");
    assert!(!filter.match_(&metadata("content-type", "image/png")), "the value is a wildcard");
    assert!(!filter.match_(&metadata("other", "text/plain")));
    assert!(BatchJobKV::default().match_(&metadata("anything", "at all")), "an empty filter matches everything");
}

#[test]
fn a_retry_policy_takes_a_duration_as_text_or_a_number() {
    let retry = |json: &str| serde_json::from_str::<BatchJobRetry>(json);
    assert_eq!(retry(r#"{"attempts":3,"delay":"1s"}"#).unwrap().delay, 1_000_000_000);
    assert_eq!(retry(r#"{"delay":"250ms"}"#).unwrap().delay, 250_000_000);
    assert_eq!(retry(r#"{"delay":500}"#).unwrap().delay, 500);
    assert_eq!(retry(r#"{"delay":1.9}"#).unwrap().delay, 1);
    assert_eq!(retry(r#"{"delay":" 42 "}"#).unwrap().delay, 42, "text that is a number counts nanoseconds");
    assert_eq!(retry(r#"{"delay":null}"#).unwrap().delay, 0);
    assert_eq!(retry("{}").unwrap().attempts, 0);
}

#[test]
fn a_retry_policy_refuses_what_is_no_duration_and_writes_its_delay_as_a_number() {
    let retry = |json: &str| serde_json::from_str::<BatchJobRetry>(json);
    assert!(retry(r#"{"delay":"soon"}"#).is_err());
    assert!(retry(r#"{"delay":[1]}"#).is_err(), "a duration is a number or a text");
    assert_eq!(serde_json::to_value(retry(r#"{"attempts":2,"delay":"2ns"}"#).unwrap()).unwrap(), serde_json::json!({"attempts": 2, "delay": 2}));
}

#[test]
fn a_retry_policy_with_a_negative_value_is_not_valid() {
    let invalid = |attempts: i64, delay: i64| BatchJobRetry { line: 1, col: 5, attempts, delay };
    assert!(invalid(0, 0).ensure_valid().is_ok());
    for refused in [invalid(-1, 0), invalid(0, -1)] {
        let error = yaml_error(refused.ensure_valid().unwrap_err());
        assert_eq!((error.line, error.col, error.msg.as_str()), (1, 5, "Invalid arguments specified"));
    }
}

#[test]
fn the_snowball_settings_need_a_positive_batch_and_a_size() {
    let snowball = |batch: i64, smaller_than: &str| BatchJobSnowball { line: 4, col: 6, batch: Some(batch), smaller_than: Some(smaller_than.into()), ..Default::default() };
    assert!(snowball(100, "5MiB").ensure_valid().is_ok());
    let error = yaml_error(snowball(0, "5MiB").ensure_valid().unwrap_err());
    assert_eq!((error.line, error.col, error.msg.as_str()), (4, 6, "batch number should be non positive zero"));
    assert!(yaml_error(snowball(-1, "5MiB").ensure_valid().unwrap_err()).msg.contains("batch"));
    let error = yaml_error(snowball(1, "lots").ensure_valid().unwrap_err());
    assert_eq!((error.line, error.col), (4, 6));
    assert!(error.msg.contains("lots"), "{}", error.msg);
}

#[test]
fn a_size_filter_bounds_the_objects_and_its_bounds_must_not_cross() {
    let filter = |lower: i64, upper: i64| BatchJobSizeFilter { line: 2, col: 3, lower_bound: BatchJobSize(lower), upper_bound: BatchJobSize(upper) };
    assert!(filter(0, 0).in_range(0) && filter(0, 0).in_range(i64::MAX), "no bound, no limit");
    assert!(filter(10, 0).in_range(10) && !filter(10, 0).in_range(9), "a lower bound alone");
    assert!(filter(0, 10).in_range(10) && !filter(0, 10).in_range(11), "an upper bound alone");
    assert!(filter(5, 10).in_range(7) && !filter(5, 10).in_range(4) && !filter(5, 10).in_range(11));

    assert!(filter(0, 0).ensure_valid().is_ok() && filter(5, 0).ensure_valid().is_ok() && filter(0, 5).ensure_valid().is_ok());
    assert!(filter(5, 10).ensure_valid().is_ok());
    for crossed in [filter(10, 10), filter(10, 5)] {
        let error = yaml_error(crossed.ensure_valid().unwrap_err());
        assert_eq!((error.line, error.col, error.msg.as_str()), (2, 3, "invalid batch-job size filter"));
    }
}

#[test]
fn a_size_of_a_job_is_a_number_or_a_humanized_text() {
    let size = |json: &str| serde_json::from_str::<BatchJobSize>(json);
    assert_eq!(size("1024").unwrap(), BatchJobSize(1024));
    assert_eq!(size("\"5MiB\"").unwrap(), BatchJobSize(5 * 1024 * 1024));
    assert_eq!(size("\"2KB\"").unwrap(), BatchJobSize(2000));
    assert!(size("\"large\"").is_err());
    assert!(size("[1]").is_err(), "a size is a number or a text");
    assert_eq!(serde_json::to_string(&BatchJobSize(77)).unwrap(), "77");
    let filter: BatchJobSizeFilter = serde_json::from_str(r#"{"lessThan":"1MiB","greaterThan":10}"#).unwrap();
    assert_eq!((filter.upper_bound, filter.lower_bound), (BatchJobSize(1 << 20), BatchJobSize(10)));
}

// ---- erasure errors ----

#[test]
fn the_shared_form_of_an_erasure_error_is_the_error_itself() {
    for error in [ErasureError::ReadQuorum, ErasureError::WriteQuorum, ErasureError::NoHealRequired] {
        assert_eq!(error.shared().to_string(), error.to_string());
        assert!(std::ptr::eq(error.shared(), error.shared()), "one value for every use");
        assert_eq!(error.shared().downcast_ref::<ErasureError>(), Some(&error));
    }
    assert_eq!(ErasureError::NoHealRequired.to_string(), "No healing is required");
}

// ---- last minute latency ----

#[test]
fn the_average_of_an_element_needs_a_count_and_a_total() {
    assert_eq!(AccElem { total: 10, size: 0, n: 2 }.avg(), Duration::from_nanos(5));
    assert_eq!(AccElem { total: 10, size: 0, n: 0 }.avg(), Duration::ZERO, "no samples");
    assert_eq!(AccElem { total: 0, size: 0, n: 3 }.avg(), Duration::ZERO, "no time spent");
    let action = AccElem { total: 10, size: 4, n: 2 }.as_timed_action();
    assert_eq!((action.acc_time, action.count, action.bytes), (10, 2, 4));
}

#[test]
fn the_latency_of_the_last_minute_goes_through_json_with_its_sixty_elements() {
    let mut latency = LastMinuteLatency::default();
    latency.totals[59] = AccElem { total: 9, size: 8, n: 7 };
    latency.last_sec = 123;
    let json = serde_json::to_value(latency).unwrap();
    assert_eq!(json["Totals"].as_array().unwrap().len(), 60);
    assert_eq!(json["LastSec"], 123);
    let back: LastMinuteLatency = serde_json::from_value(json.clone()).unwrap();
    assert_eq!((back.totals[59].total, back.totals[59].n, back.last_sec), (9, 7, 123));

    let mut not_a_list = json.clone();
    not_a_list["Totals"] = serde_json::json!("sixty");
    assert!(serde_json::from_value::<LastMinuteLatency>(not_a_list).is_err());
    let mut short = json;
    short["Totals"].as_array_mut().unwrap().pop();
    assert!(serde_json::from_value::<LastMinuteLatency>(short).unwrap_err().to_string().contains("expected 60 elements"));
}

fn array_error(error: &anyhow::Error) -> Option<msgp::ArrayError> {
    s3lite_errkit::find::<_, msgp::ArrayError>(error).copied()
}

#[test]
fn the_msgp_arrays_of_the_last_minute_types_must_have_their_length() {
    // LastMinuteHistogram: an array of 6 latencies
    let mut histogram = LastMinuteHistogram::default();
    let encoded = histogram.encode_msg(Vec::new());
    assert_eq!(encoded[0], 0x96);
    let mut shorter = encoded.clone();
    shorter[0] = 0x95;
    assert_eq!(array_error(&histogram.unmarshal_msg(&shorter).unwrap_err()), Some(msgp::ArrayError { wanted: 6, got: 5 }));

    // LastMinuteLatency: a map whose "Totals" is an array of 60 elements
    let mut latency = LastMinuteLatency::default();
    let mut wrong_totals = vec![0x82, 0xa6];
    wrong_totals.extend_from_slice(b"Totals");
    wrong_totals.extend_from_slice(&[0xdc, 0x00, 59]);
    wrong_totals.extend_from_slice(&[0xc0; 59]);
    assert_eq!(array_error(&latency.unmarshal_msg(&wrong_totals).unwrap_err()), Some(msgp::ArrayError { wanted: 60, got: 59 }));
}

// ---- wrong-length arrays of the tuple encoded storage types ----

/// `bytes` is a msgpack array of `count` values: the same bytes with the array header of `count + 1`, an array of the wrong
/// size.
fn with_longer_array_header(bytes: &[u8], count: usize) -> Vec<u8> {
    let mut longer = vec![0xdc];
    longer.extend_from_slice(&((count + 1) as u16).to_be_bytes());
    let header_len = if bytes[0] == 0xdc { 3 } else { 1 };
    longer.extend_from_slice(&bytes[header_len..]);
    longer
}

fn array_count(bytes: &[u8]) -> usize {
    match bytes[0] {
        0x90..=0x9f => (bytes[0] & 0x0f) as usize,
        0xdc => u16::from_be_bytes([bytes[1], bytes[2]]) as usize,
        other => panic!("not an array: {other:#x}"),
    }
}

macro_rules! tuple_wants_its_length {
    ($test:ident, $type:ty) => {
        #[test]
        fn $test() {
            let encoded = <$type>::default().marshal_msg(Vec::new()).unwrap();
            let count = array_count(&encoded);
            let error = <$type>::default().unmarshal_msg(&with_longer_array_header(&encoded, count)).unwrap_err();
            assert_eq!(array_error(&error), Some(msgp::ArrayError { wanted: count as u32, got: count as u32 + 1 }));
        }
    };
}

tuple_wants_its_length!(a_disk_info_wants_its_field_count, DiskInfo);
tuple_wants_its_length!(a_file_info_wants_its_field_count, FileInfo);
tuple_wants_its_length!(the_versions_of_a_file_want_their_field_count, FileInfoVersions);
tuple_wants_its_length!(a_volume_wants_its_field_count, VolInfo);

#[test]
fn the_list_of_volumes_rejects_a_count_beyond_its_bytes_and_an_element_of_the_wrong_size() {
    // three elements announced, none present
    let error = vols_info_unmarshal_msg(&mut Vec::new(), &[0x93]).unwrap_err();
    assert!(array_error(&error).is_none() && !error.to_string().is_empty());
    // one element that is an array of 4
    let error = vols_info_unmarshal_msg(&mut Vec::new(), &[0x91, 0x94, 0xa0, 0xc0, 0xc0, 0xc0]).unwrap_err();
    assert_eq!(array_error(&error), Some(msgp::ArrayError { wanted: 3, got: 4 }));
}

#[test]
fn the_backend_type_is_a_msgpack_integer() {
    let encoded = backend_type_marshal_msg(&2, Vec::new()).unwrap();
    assert_eq!(encoded, vec![2]);
    let mut decoded: BackendType = 0;
    assert!(backend_type_unmarshal_msg(&mut decoded, &encoded).unwrap().is_empty());
    assert_eq!(decoded, 2);
    assert!(backend_type_unmarshal_msg(&mut decoded, &[]).is_err());
}

#[test]
fn the_size_of_an_object_attributes_response_is_left_out_when_zero() {
    let empty = serde_json::to_value(GetObjectAttributesResponse::default()).unwrap();
    assert!(empty.get("ObjectSize").is_none() && empty.get("ETag").is_none());
    let sized = serde_json::to_value(GetObjectAttributesResponse { object_size: 5, ..Default::default() }).unwrap();
    assert_eq!(sized["ObjectSize"], 5);
}
