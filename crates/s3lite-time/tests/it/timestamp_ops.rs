//! The operations of `Timestamp` with Go's semantics (checked against the Go table in the s3select tests as well).
use s3lite_time::Timestamp;
use std::time::Duration;

fn parse_timestamp(text: &str) -> Timestamp {
    Timestamp::parse_rfc3339(text).unwrap()
}

#[test]
fn add_and_sub_a_duration_carry_into_the_next_unit() {
    let base = parse_timestamp("2020-12-31T23:59:59.5Z");
    assert_eq!((base + Duration::from_millis(500)).to_rfc3339_nano(), "2021-01-01T00:00:00Z");
    assert_eq!((base - Duration::from_secs(86_400 * 366)).to_rfc3339_nano(), "2019-12-31T23:59:59.5Z");
    let mut test_base = base;
    test_base += Duration::from_secs(1);
    test_base -= Duration::from_millis(1500);
    assert_eq!(test_base, base - Duration::from_millis(500));
}

#[test]
fn truncate_and_round_count_from_the_zero_time() {
    let x = parse_timestamp("2020-01-01T10:35:12Z");
    assert_eq!(x.truncate(Duration::from_secs(3600)).to_rfc3339_secs(), "2020-01-01T10:00:00Z");
    assert_eq!(x.round(Duration::from_secs(3600)).to_rfc3339_secs(), "2020-01-01T11:00:00Z");
    assert_eq!(parse_timestamp("2020-01-01T10:30:00Z").round(Duration::from_secs(3600)).to_rfc3339_secs(), "2020-01-01T11:00:00Z", "halves round up");
    // a week counts from Monday 0001-01-01, so 2020-01-01 (a Wednesday) truncates to Monday 2019-12-30
    assert_eq!(x.truncate(Duration::from_secs(7 * 86_400)).to_rfc3339_secs(), "2019-12-30T00:00:00Z");
    assert_eq!(x.truncate(Duration::ZERO), x);
}

#[test]
fn add_date_normalises_like_go() {
    assert_eq!(parse_timestamp("2021-01-31T00:00:00Z").add_date(0, 1, 0).to_rfc3339_secs(), "2021-03-03T00:00:00Z");
    assert_eq!(parse_timestamp("2020-01-31T00:00:00Z").add_date(0, 1, 0).to_rfc3339_secs(), "2020-03-02T00:00:00Z");
    assert_eq!(parse_timestamp("2020-02-29T12:00:00Z").add_date(1, 0, 0).to_rfc3339_secs(), "2021-03-01T12:00:00Z");
    assert_eq!(parse_timestamp("2020-03-15T00:00:00Z").add_date(0, -15, 0).to_rfc3339_secs(), "2018-12-15T00:00:00Z");
}

#[test]
fn durations_between_instants_never_go_negative() {
    let (first, second) = (parse_timestamp("2020-01-01T00:00:00Z"), parse_timestamp("2020-01-01T00:00:10.25Z"));
    assert_eq!(second.saturating_duration_since(first), Duration::from_millis(10_250));
    assert_eq!(first.saturating_duration_since(second), Duration::ZERO);
}

