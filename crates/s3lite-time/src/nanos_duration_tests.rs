//! Unit tests of the serde adapter for a field that the reference wrote as an integer nanosecond
//! count.

use std::time::Duration;

#[derive(serde::Serialize, serde::Deserialize, Debug, PartialEq)]
struct Timeout {
    #[serde(with = "crate::nanos_duration")]
    value: Duration,
}

#[test]
fn a_reference_duration_is_written_as_nanoseconds() {
    assert_eq!(serde_json::to_string(&Timeout { value: Duration::from_millis(5) }).unwrap(), r#"{"value":5000000}"#);
    assert_eq!(serde_json::to_string(&Timeout { value: Duration::ZERO }).unwrap(), r#"{"value":0}"#);
}

#[test]
fn a_duration_the_reference_form_cannot_hold_is_written_as_the_largest_one() {
    assert_eq!(
        serde_json::to_string(&Timeout { value: Duration::new(u64::MAX, 0) }).unwrap(),
        format!(r#"{{"value":{}}}"#, i64::MAX)
    );
}

#[test]
fn the_reference_form_and_the_struct_form_this_port_wrote_earlier_both_read() {
    assert_eq!(
        serde_json::from_str::<Timeout>(r#"{"value":5000000}"#).unwrap().value,
        Duration::from_millis(5)
    );
    assert_eq!(
        serde_json::from_str::<Timeout>(r#"{"value":{"secs":5,"nanos":250}}"#).unwrap().value,
        Duration::new(5, 250)
    );
}

#[test]
fn a_negative_reference_duration_reads_as_zero() {
    assert_eq!(serde_json::from_str::<Timeout>(r#"{"value":-5}"#).unwrap().value, Duration::ZERO);
}

#[test]
fn a_form_that_is_neither_of_the_two_is_refused() {
    assert!(serde_json::from_str::<Timeout>(r#"{"value":"5s"}"#).is_err());
}

