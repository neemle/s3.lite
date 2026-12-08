//! Unit tests of the serde adapter for a field that names the reference timestamp form explicitly.

use crate::Timestamp;

#[derive(serde::Serialize, serde::Deserialize, Debug, PartialEq, Default)]
struct Stamped {
    #[serde(with = "crate::rfc3339_field")]
    at: Timestamp,
}

#[test]
fn the_adapter_writes_and_reads_what_reference_wrote() {
    let at = Timestamp::parse_rfc3339("2025-01-02T03:04:05.5Z").unwrap();
    assert_eq!(serde_json::to_string(&Stamped { at }).unwrap(), r#"{"at":"2025-01-02T03:04:05.5Z"}"#);
    assert_eq!(serde_json::from_str::<Stamped>(r#"{"at":"2025-01-02T03:04:05.5Z"}"#).unwrap().at, at);
}

#[test]
fn null_leaves_the_zero_time() {
    let field: Stamped = serde_json::from_str(r#"{"at":null}"#).unwrap();
    assert!(field.at.is_zero());
}

#[test]
fn text_that_is_not_a_reference_timestamp_is_refused() {
    assert!(serde_json::from_str::<Stamped>(r#"{"at":"not a time"}"#).is_err());
}

