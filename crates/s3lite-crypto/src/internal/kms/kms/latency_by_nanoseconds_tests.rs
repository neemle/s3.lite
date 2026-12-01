//! The latency histogram in JSON: every bucket bound is written as its nanoseconds.
use super::*;
use crate::internal::kms::kms::Metrics;
use std::collections::HashMap;

#[test]
fn a_bucket_bound_is_a_key_so_it_is_written_in_nanoseconds() {
    let metrics = Metrics { req_ok: 3, req_err: 1, req_fail: 0, latency: HashMap::from([(Duration::from_millis(10), 7u64), (Duration::from_secs(1), 2u64)]) };
    let json = serde_json::to_value(&metrics).expect("the metrics serialize");
    assert_eq!(json["kms_req_success"], 3);
    assert_eq!(json["kms_req_error"], 1);
    assert_eq!(json["kms_req_failure"], 0);
    assert_eq!(json["kms_resp_time"]["10000000"], 7);
    assert_eq!(json["kms_resp_time"]["1000000000"], 2);

    let text = serde_json::to_string(&metrics).expect("the metrics serialize");
    let back: Metrics = serde_json::from_str(&text).expect("the same JSON parses back");
    assert_eq!(back.latency, metrics.latency);
    assert_eq!((back.req_ok, back.req_err, back.req_fail), (3, 1, 0));
}

#[test]
fn an_empty_histogram_is_an_empty_object() {
    let back: Metrics = serde_json::from_str(r#"{"kms_req_success":0,"kms_req_error":0,"kms_req_failure":0,"kms_resp_time":{}}"#).expect("a metrics object without buckets");
    assert!(back.latency.is_empty());
}

#[test]
fn a_bucket_bound_that_is_not_a_number_of_nanoseconds_is_refused() {
    let head = r#"{"kms_req_success":0,"kms_req_error":0,"kms_req_failure":0,"kms_resp_time":"#;
    for text in [head.to_string() + r#"{"10ms":1}}"#, head.to_string() + r#"{"not-a-number":1}}"#] {
        assert!(serde_json::from_str::<Metrics>(&text).is_err(), "{text} names no bucket");
    }
}
#[test]
fn a_histogram_that_is_not_a_map_of_counts_is_refused() {
    for tail in [r#""kms_resp_time":[]"#, r#""kms_resp_time":5"#, r#""kms_resp_time":{"10":true}"#] {
        let text = format!(r#"{{"kms_req_success":0,"kms_req_error":0,"kms_req_failure":0,{tail}}}"#);
        assert!(serde_json::from_str::<Metrics>(&text).is_err(), "{text} is not a histogram of counts");
    }
}
