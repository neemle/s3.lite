//! The operations of `Timestamp` with Go's semantics (checked against the Go table in the s3select tests as well).
use s3lite_time::Timestamp;
use std::time::Duration;

fn t(s: &str) -> Timestamp {
    Timestamp::parse_rfc3339(s).unwrap()
}

#[test]
fn add_and_sub_a_duration_carry_into_the_next_unit() {
    let base = t("2020-12-31T23:59:59.5Z");
    assert_eq!((base + Duration::from_millis(500)).to_rfc3339_nano(), "2021-01-01T00:00:00Z");
    assert_eq!((base - Duration::from_secs(86_400 * 366)).to_rfc3339_nano(), "2019-12-31T23:59:59.5Z");
    let mut m = base;
    m += Duration::from_secs(1);
    m -= Duration::from_millis(1500);
    assert_eq!(m, base - Duration::from_millis(500));
    assert_eq!((&base + Duration::from_secs(1)).to_rfc3339_secs(), "2021-01-01T00:00:00Z");
}

#[test]
fn truncate_and_round_count_from_the_zero_time() {
    let x = t("2020-01-01T10:35:12Z");
    assert_eq!(x.truncate(Duration::from_secs(3600)).to_rfc3339_secs(), "2020-01-01T10:00:00Z");
    assert_eq!(x.round(Duration::from_secs(3600)).to_rfc3339_secs(), "2020-01-01T11:00:00Z");
    assert_eq!(t("2020-01-01T10:30:00Z").round(Duration::from_secs(3600)).to_rfc3339_secs(), "2020-01-01T11:00:00Z", "halves round up");
    // a week counts from Monday 0001-01-01, so 2020-01-01 (a Wednesday) truncates to Monday 2019-12-30
    assert_eq!(x.truncate(Duration::from_secs(7 * 86_400)).to_rfc3339_secs(), "2019-12-30T00:00:00Z");
    assert_eq!(x.truncate(Duration::ZERO), x);
}

#[test]
fn add_date_normalises_like_go() {
    assert_eq!(t("2021-01-31T00:00:00Z").add_date(0, 1, 0).to_rfc3339_secs(), "2021-03-03T00:00:00Z");
    assert_eq!(t("2020-01-31T00:00:00Z").add_date(0, 1, 0).to_rfc3339_secs(), "2020-03-02T00:00:00Z");
    assert_eq!(t("2020-02-29T12:00:00Z").add_date(1, 0, 0).to_rfc3339_secs(), "2021-03-01T12:00:00Z");
    assert_eq!(t("2020-03-15T00:00:00Z").add_date(0, -15, 0).to_rfc3339_secs(), "2018-12-15T00:00:00Z");
}

#[test]
fn durations_between_instants_never_go_negative() {
    let (a, b) = (t("2020-01-01T00:00:00Z"), t("2020-01-01T00:00:10.25Z"));
    assert_eq!(b.saturating_duration_since(a), Duration::from_millis(10_250));
    assert_eq!(a.saturating_duration_since(b), Duration::ZERO);
}

#[test]
fn fixed_layouts_print_and_parse_exactly() {
    let x = t("2023-11-14T22:13:20.12Z");
    assert_eq!(x.to_rfc3339_nano(), "2023-11-14T22:13:20.12Z");
    assert_eq!(x.to_rfc3339_secs(), "2023-11-14T22:13:20Z");
    assert_eq!(x.to_http_date(), "Tue, 14 Nov 2023 22:13:20 GMT");
    assert_eq!(x.to_iso8601_basic(), "20231114T221320Z");
    assert_eq!(x.to_date_stamp(), "20231114");
    assert_eq!(Timestamp::parse_iso8601_basic("20231114T221320Z").unwrap().to_rfc3339_secs(), "2023-11-14T22:13:20Z");
    assert_eq!(Timestamp::parse_date_stamp("20231114").unwrap().to_rfc3339_secs(), "2023-11-14T00:00:00Z");
    for bad in ["2023111T221320Z", "20231114T221320", "20231114 221320Z", "", "2023-11-14"] {
        assert!(Timestamp::parse_iso8601_basic(bad).is_err(), "{bad}");
    }
    for bad in ["2023111", "202311145", "2023-11-14", ""] {
        assert!(Timestamp::parse_date_stamp(bad).is_err(), "{bad}");
    }
    assert_eq!(Timestamp::from_secs_nanos(1, 1_500_000_000), Timestamp::from_secs_nanos(2, 500_000_000));
    assert_eq!(Timestamp::from_unix_millis(1_700_000_000_120).to_rfc3339_nano(), "2023-11-14T22:13:20.12Z");
}
