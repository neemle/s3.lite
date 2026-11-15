use s3lite_time::{duration_string, go_duration, parse_duration, parse_signed_duration, SignedDuration};
use std::time::Duration;

#[derive(serde::Serialize, serde::Deserialize, Debug, PartialEq)]
struct Held {
    #[serde(with = "go_duration")]
    every: Duration,
}

#[test]
fn go_duration_is_written_as_nanoseconds() {
    let held = Held { every: Duration::from_millis(1500) };
    assert_eq!(serde_json::to_string(&held).unwrap(), r#"{"every":1500000000}"#);
}

#[test]
fn go_duration_reads_what_go_wrote_and_the_native_struct_form() {
    let go: Held = serde_json::from_str(r#"{"every":2000000000}"#).unwrap();
    assert_eq!(go.every, Duration::from_secs(2));
    let native: Held = serde_json::from_str(r#"{"every":{"secs":3,"nanos":5}}"#).unwrap();
    assert_eq!(native.every, Duration::new(3, 5));
    let negative: Held = serde_json::from_str(r#"{"every":-5}"#).unwrap();
    assert_eq!(negative.every, Duration::ZERO);
}

#[test]
fn signed_duration_json_is_the_bare_integer() {
    assert_eq!(serde_json::to_string(&SignedDuration(-7)).unwrap(), "-7");
    let back: SignedDuration = serde_json::from_str("1500000000").unwrap();
    assert_eq!(back.to_string(), "1.5s");
}

#[test]
fn std_parse_refuses_what_it_cannot_hold() {
    assert_eq!(parse_duration("1h2m3.5s").unwrap(), Duration::new(3723, 500_000_000));
    assert!(parse_duration("-1s").is_err());
    assert_eq!(parse_signed_duration("-1s").unwrap(), SignedDuration(-1_000_000_000));
}

#[test]
fn duration_string_matches_go_spelling() {
    assert_eq!(duration_string(Duration::from_micros(1500)), "1.5ms");
    assert_eq!(duration_string(Duration::from_secs(3723)), "1h2m3s");
    assert_eq!(duration_string(Duration::ZERO), "0s");
}
