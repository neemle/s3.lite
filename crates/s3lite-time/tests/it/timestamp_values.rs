//! Construction, comparison, formatting and parsing of `Timestamp` values.
use chrono::Datelike as _;
use s3lite_time::{Timestamp, ZERO_TIME_UNIX};
use std::time::{Duration, SystemTime};

fn at(text: &str) -> Timestamp {
    Timestamp::parse_rfc3339(text).unwrap()
}

#[test]
fn only_year_one_is_the_zero_time() {
    assert!(Timestamp::default().is_zero());
    assert!(Timestamp::zero().is_zero());
    assert_eq!(Timestamp::zero().unix(), ZERO_TIME_UNIX);
    assert!(!Timestamp::epoch().is_zero(), "the unix epoch is an ordinary instant");
    assert!(!Timestamp::from_unix(ZERO_TIME_UNIX, 1).unwrap().is_zero(), "a fraction of a second is not zero");
    assert_eq!(Timestamp::epoch().unix(), 0);
}

#[test]
fn construction_from_unix_seconds() {
    assert_eq!(Timestamp::from_unix(1_700_000_000, 5).unwrap().to_rfc3339_nano(), "2023-11-14T22:13:20.000000005Z");
    assert!(Timestamp::from_unix(i64::MAX, 0).is_none(), "out of the chrono range");
    assert_eq!(Timestamp::from_secs_nanos(10, -1).to_rfc3339_nano(), "1970-01-01T00:00:09.999999999Z", "negative nanoseconds borrow a second");
    assert_eq!(Timestamp::from_secs_nanos(10, 2_500_000_000).to_rfc3339_nano(), "1970-01-01T00:00:12.5Z", "large nanoseconds carry");
    assert!(Timestamp::from_secs_nanos(i64::MAX, 0).is_zero(), "an out of range value is the zero time");
}

#[test]
fn comparisons_accept_values_and_references() {
    let (early, late) = (at("2020-01-01T00:00:00Z"), at("2020-01-01T00:00:01Z"));
    assert!(early.is_before(late) && !late.is_before(early) && !early.is_before(early));
    assert!(late.is_after(&early) && !early.is_after(&late) && !late.is_after(late));
    assert!(early.is_equal(&early) && !early.is_equal(late));
    assert!(early < late);
}

#[test]
fn elapsed_and_remaining_time_saturate_at_zero() {
    let past = Timestamp::now() - Duration::from_secs(3600);
    assert!(past.elapsed() >= Duration::from_secs(3600));
    assert_eq!(past.until_now(), Duration::ZERO);
    let future = Timestamp::now() + Duration::from_secs(3600);
    assert_eq!(future.elapsed(), Duration::ZERO);
    assert!(future.until_now() > Duration::from_secs(3590));
}

#[test]
fn a_gap_longer_than_292_years_saturates_like_the_reference() {
    let gap = Timestamp::now().saturating_duration_since(Timestamp::zero());
    assert_eq!(gap, Duration::from_nanos(i64::MAX as u64));
}

#[test]
fn rounding_goes_down_below_half_a_unit() {
    let x = at("2020-01-01T10:20:00Z");
    assert_eq!(x.round(Duration::from_secs(3600)).to_rfc3339_secs(), "2020-01-01T10:00:00Z");
    assert_eq!(x.round(Duration::ZERO), x);
}

#[test]
fn text_forms() {
    let x = at("2023-11-14T22:13:20.120Z");
    assert_eq!(x.to_rfc3339_nano(), "2023-11-14T22:13:20.12Z");
    assert_eq!(at("2023-11-14T22:13:20Z").to_rfc3339_nano(), "2023-11-14T22:13:20Z");
    assert_eq!(x.to_rfc3339_secs(), "2023-11-14T22:13:20Z");
    assert_eq!(x.to_http_date(), "Tue, 14 Nov 2023 22:13:20 GMT");
    assert_eq!(x.to_iso8601_basic(), "20231114T221320Z");
    assert_eq!(at("2023-11-14T23:13:20+01:00").to_rfc3339_secs(), "2023-11-14T22:13:20Z", "offsets are converted to UTC");
    assert!(Timestamp::parse_rfc3339("yesterday").is_err());
}

#[test]
fn iso8601_basic_is_parsed_strictly() {
    assert_eq!(Timestamp::parse_iso8601_basic("20231114T221320Z").unwrap().unix(), 1_700_000_000);
    assert!(Timestamp::parse_iso8601_basic("2023-11-14").is_err());
    assert!(Timestamp::parse_iso8601_basic("20231114T221320").is_err());
    // chrono accepts a short month field, the text is not what the layout prints
    assert!(Timestamp::parse_iso8601_basic("2023114T221320Z").is_err());
}

#[test]
fn unix_nanoseconds_wrap_like_the_reference() {
    assert_eq!(Timestamp::from_unix(1, 5).unwrap().unix_nanos(), 1_000_000_005);
    assert_eq!(Timestamp::zero().unix_nanos(), ZERO_TIME_UNIX.wrapping_mul(1_000_000_000));
}

#[test]
fn conversions_and_formatting() {
    let x = at("2023-11-14T22:13:20Z");
    let system: SystemTime = x.into();
    assert_eq!(Timestamp::from(system), x);
    let chrono_value: chrono::DateTime<chrono::Utc> = x.into();
    assert_eq!(Timestamp::from(chrono_value), x);
    assert_eq!(Timestamp::from(&x), x);
    assert_eq!(format!("{x}"), format!("{chrono_value}"));
    assert_eq!(format!("{x:?}"), format!("{chrono_value:?}"));
    assert_eq!(x.year(), 2023, "reads go through Deref to chrono");
}

#[test]
fn json_is_reference_rfc3339_with_null_as_zero() {
    let x = at("2023-11-14T22:13:20.5Z");
    assert_eq!(serde_json::to_string(&x).unwrap(), "\"2023-11-14T22:13:20.5Z\"");
    assert_eq!(serde_json::from_str::<Timestamp>("\"2023-11-14T22:13:20.5Z\"").unwrap(), x);
    assert!(serde_json::from_str::<Timestamp>("null").unwrap().is_zero());
    assert!(serde_json::from_str::<Timestamp>("\"not a time\"").is_err());
    assert!(serde_json::from_str::<Timestamp>("12").is_err());
}

#[test]
fn the_difference_of_two_instants_is_a_chrono_duration() {
    let (early, late) = (at("2020-01-01T00:00:00Z"), at("2020-01-01T00:00:01.5Z"));
    assert_eq!((late - early).num_milliseconds(), 1500);
    assert_eq!((early - late).num_milliseconds(), -1500);
}

#[test]
fn a_chrono_duration_can_be_added_and_subtracted() {
    let base = at("2020-01-01T00:00:00Z");
    assert_eq!((base + chrono::Duration::hours(1)).to_rfc3339_secs(), "2020-01-01T01:00:00Z");
    assert_eq!((base - chrono::Duration::hours(1)).to_rfc3339_secs(), "2019-12-31T23:00:00Z");
}
