//! Unit tests of `Timestamp`: the reference's zero time, the text forms the reference writes, the arithmetic
//! counted from the zero time, and the conversions to chrono, std and back.

use super::{Timestamp, ZERO_TIME_UNIX};
use chrono::{Duration as CDuration, Datelike as _, Timelike as _};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

fn at(text: &str) -> Timestamp {
    Timestamp::parse_rfc3339(text).unwrap()
}

#[test]
fn the_zero_time_is_year_one_and_the_epoch_is_an_ordinary_instant() {
    assert_eq!(ZERO_TIME_UNIX, -62_135_596_800);
    assert!(Timestamp::zero().is_zero());
    assert!(Timestamp::default().is_zero());
    assert_eq!(Timestamp::zero().unix(), ZERO_TIME_UNIX);
    assert!(!Timestamp::epoch().is_zero());
    assert_eq!(Timestamp::epoch().unix(), 0);
    assert!(!at("0001-01-01T00:00:00.000000001Z").is_zero());
}

#[test]
fn from_unix_accepts_a_real_instant_and_refuses_an_impossible_one() {
    assert_eq!(Timestamp::from_unix(0, 0), Some(Timestamp::epoch()));
    assert_eq!(Timestamp::from_unix(0, 500_000_000).unwrap().timestamp_subsec_nanos(), 500_000_000);
    assert_eq!(Timestamp::from_unix(0, 1_000_000_000), None);
    assert_eq!(Timestamp::from_unix(i64::MAX, 0), None);
}

#[test]
fn from_secs_nanos_carries_like_the_reference_and_gives_the_zero_time_out_of_range() {
    let ahead = Timestamp::from_secs_nanos(0, 1_500_000_000);
    assert_eq!(ahead.unix(), 1);
    assert_eq!(ahead.timestamp_subsec_nanos(), 500_000_000);
    let behind = Timestamp::from_secs_nanos(1, -500_000_000);
    assert_eq!(behind.unix(), 0);
    assert_eq!(behind.timestamp_subsec_nanos(), 500_000_000);
    assert_eq!(Timestamp::from_secs_nanos(i64::MAX, 0), Timestamp::zero());
}

#[test]
fn the_comparison_helpers_take_a_value_or_a_reference() {
    let earlier = at("2025-01-01T00:00:00Z");
    let later = at("2025-06-01T00:00:00Z");
    assert!(earlier.is_before(later));
    assert!(later.is_after(earlier));
    assert!(earlier.is_before(&later));
    assert!(later.is_after(&earlier));
    assert!(earlier.is_equal(earlier));
    assert!(earlier.is_equal(&earlier));
    assert!(!earlier.is_before(earlier));
    assert!(earlier < later);
    assert_eq!(earlier.max(later), later);
}

#[test]
fn elapsed_and_until_now_never_report_a_negative_wait() {
    let past = Timestamp::now() - CDuration::seconds(30);
    let future = Timestamp::now() + CDuration::seconds(300);
    assert!(past.elapsed() >= Duration::from_secs(30));
    assert!(future.elapsed() == Duration::ZERO);
    assert!(future.until_now() >= Duration::from_secs(299));
    assert!(past.until_now() == Duration::ZERO);
}

#[test]
fn the_difference_of_two_instants_never_goes_negative_and_saturates_like_the_reference() {
    let later = at("2020-01-01T00:00:00Z");
    let earlier = at("2019-01-01T00:00:00Z");
    assert_eq!(later.saturating_duration_since(earlier), Duration::from_nanos(365 * 86_400_000_000_000));
    assert_eq!(earlier.saturating_duration_since(later), Duration::ZERO);
    assert_eq!(later.saturating_duration_since(Timestamp::zero()), Duration::from_nanos(i64::MAX as u64));
}

#[test]
fn truncate_and_round_count_from_the_year_one_zero_time() {
    let minute = Duration::from_secs(60);
    assert_eq!(at("2025-01-01T00:00:30Z").truncate(minute), at("2025-01-01T00:00:00Z"));
    assert_eq!(at("2025-01-01T00:00:30Z").round(minute), at("2025-01-01T00:01:00Z"));
    assert_eq!(at("2025-01-01T00:00:29Z").round(minute), at("2025-01-01T00:00:00Z"));
    assert_eq!(at("2025-01-01T00:00:30Z").truncate(Duration::ZERO), at("2025-01-01T00:00:30Z"));
    assert_eq!(at("2025-01-01T00:00:30Z").round(Duration::ZERO), at("2025-01-01T00:00:30Z"));
}

#[test]
fn add_date_carries_an_impossible_day_into_the_next_month() {
    assert_eq!(at("2025-01-31T12:00:00Z").add_date(0, 1, 0), at("2025-03-03T12:00:00Z"));
    assert_eq!(at("2024-02-29T00:00:00Z").add_date(-1, 0, 0), at("2023-03-01T00:00:00Z"));
    assert_eq!(at("2025-01-31T00:00:00Z").add_date(0, -13, 0), at("2023-12-31T00:00:00Z"));
    assert_eq!(at("2025-06-15T00:00:00Z").add_date(1, 0, 10), at("2026-06-25T00:00:00Z"));
}

#[test]
fn the_text_forms_are_the_ones_reference_prints() {
    let stamp = at("2025-01-02T03:04:05Z");
    assert_eq!(stamp.to_rfc3339_nano(), "2025-01-02T03:04:05Z");
    assert_eq!(stamp.to_rfc3339_secs(), "2025-01-02T03:04:05Z");
    assert_eq!(stamp.to_http_date(), "Thu, 02 Jan 2025 03:04:05 GMT");
    assert_eq!(stamp.to_iso8601_basic(), "20250102T030405Z");
    assert_eq!(at("2025-01-02T03:04:05.5Z").to_rfc3339_nano(), "2025-01-02T03:04:05.5Z");
    assert_eq!(at("2025-01-02T03:04:05.001Z").to_rfc3339_nano(), "2025-01-02T03:04:05.001Z");
    assert_eq!(at("2025-01-02T03:04:05.000000001Z").to_rfc3339_nano(), "2025-01-02T03:04:05.000000001Z");
    assert_eq!(Timestamp::zero().to_rfc3339_nano(), "0001-01-01T00:00:00Z");
}

#[test]
fn rfc3339_text_with_an_offset_becomes_the_utc_instant() {
    assert_eq!(at("2025-01-02T05:04:05+02:00"), at("2025-01-02T03:04:05Z"));
    assert!(Timestamp::parse_rfc3339("not a time").is_err());
}

#[test]
fn iso8601_basic_is_parsed_only_when_the_text_is_exactly_what_it_prints() {
    assert_eq!(Timestamp::parse_iso8601_basic("20250102T030405Z").unwrap(), at("2025-01-02T03:04:05Z"));
    assert!(Timestamp::parse_iso8601_basic("2025102T030405Z").is_err());
    assert!(Timestamp::parse_iso8601_basic("not a date").is_err());
}

#[test]
fn unix_nanos_wraps_outside_the_range_an_int64_can_hold() {
    assert_eq!(at("2025-01-01T00:00:00Z").unix_nanos(), 1_735_689_600_000_000_000);
    assert!(at("2262-04-12T00:00:00Z").unix_nanos() < 0);
    assert!(at("1677-09-21T00:00:00Z").unix_nanos() > 0);
}

#[test]
fn the_newtype_converts_with_chrono_and_std_in_both_directions() {
    let chrono_value = at("2025-01-02T03:04:05Z").0;
    assert_eq!(Timestamp::from(chrono_value), at("2025-01-02T03:04:05Z"));
    assert_eq!(chrono::DateTime::<chrono::Utc>::from(at("2025-01-02T03:04:05Z")), chrono_value);
    assert_eq!(Timestamp::from(UNIX_EPOCH), Timestamp::epoch());
    assert_eq!(SystemTime::from(Timestamp::epoch()), UNIX_EPOCH);
    assert_eq!(Timestamp::from(&at("2025-01-02T03:04:05Z")), at("2025-01-02T03:04:05Z"));
}

#[test]
fn deref_reaches_the_chrono_calendar_and_clock() {
    let stamp = at("2025-01-02T03:04:05.250Z");
    assert_eq!(stamp.year(), 2025);
    assert_eq!(stamp.month(), 1);
    assert_eq!(stamp.day(), 2);
    assert_eq!(stamp.hour(), 3);
    assert_eq!(stamp.timestamp_subsec_nanos(), 250_000_000);
    assert!(format!("{stamp:?}").contains("2025-01-02T03:04:05"));
    assert!(format!("{stamp}").contains("2025-01-02 03:04:05"));
}

#[test]
fn the_operators_add_and_sub_in_both_duration_flavours() {
    let stamp = at("2025-01-02T03:04:05Z");
    assert_eq!(stamp + CDuration::days(1), at("2025-01-03T03:04:05Z"));
    assert_eq!(stamp - CDuration::days(1), at("2025-01-01T03:04:05Z"));
    assert_eq!(stamp + Duration::from_millis(500), at("2025-01-02T03:04:05.5Z"));
    assert_eq!(stamp - Duration::from_secs(3600), at("2025-01-02T02:04:05Z"));
    assert_eq!(at("2025-01-02T00:00:00Z") - at("2025-01-01T00:00:00Z"), CDuration::days(1));
    let mut moved = stamp;
    moved += Duration::from_secs(1);
    assert_eq!(moved, at("2025-01-02T03:04:06Z"));
    moved -= Duration::from_secs(1);
    assert_eq!(moved, stamp);
    assert_eq!(Timestamp::epoch() - Duration::from_secs(1), at("1969-12-31T23:59:59Z"));
}

#[test]
fn json_is_the_reference_rfc3339_text_and_null_is_the_zero_time() {
    assert_eq!(serde_json::to_string(&Timestamp::zero()).unwrap(), r#""0001-01-01T00:00:00Z""#);
    assert_eq!(serde_json::to_string(&at("2025-01-02T03:04:05.5Z")).unwrap(), r#""2025-01-02T03:04:05.5Z""#);
    assert_eq!(serde_json::from_str::<Timestamp>(r#""2025-01-02T03:04:05Z""#).unwrap(), at("2025-01-02T03:04:05Z"));
    assert!(serde_json::from_str::<Timestamp>(r#""not a time""#).is_err());
    assert!(serde_json::from_str::<Timestamp>("123").is_err());
    assert!(serde_json::from_str::<Timestamp>("{").is_err());
    let read: Timestamp = serde_json::from_str("null").unwrap();
    assert!(read.is_zero());
}
