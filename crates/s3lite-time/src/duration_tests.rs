//! Unit tests of the duration texts and of the signed reference duration: what `Duration.String()` prints,
//! what the parsers hand back, and how a signed value behaves for the consumers that hold a std duration.

use super::{SignedDuration, duration_string, parse_duration, parse_duration_nanos, parse_signed_duration};
use std::time::Duration;

const SECOND: u64 = 1_000_000_000;

#[test]
fn parse_duration_nanos_hands_the_parsed_sum_to_the_caller() {
    assert_eq!(parse_duration_nanos("1h2m3.5s").unwrap(), 3_723_500_000_000);
    assert_eq!(parse_duration_nanos("0").unwrap(), 0);
    assert_eq!(parse_duration_nanos("-5s").unwrap(), -5_000_000_000);
}

#[test]
fn parse_duration_nanos_reports_the_reference_error_text() {
    assert_eq!(
        parse_duration_nanos("1d").unwrap_err().to_string(),
        r#"time: unknown unit "d" in duration "1d""#
    );
}

#[test]
fn parse_duration_holds_only_what_std_can_represent() {
    assert_eq!(parse_duration("1.5s").unwrap(), Duration::from_millis(1500));
    assert_eq!(parse_duration("0").unwrap(), Duration::ZERO);
    assert_eq!(
        parse_duration("-5s").unwrap_err().to_string(),
        r#"time: negative duration "-5s" is not representable"#
    );
    assert_eq!(
        parse_duration("1d").unwrap_err().to_string(),
        r#"time: unknown unit "d" in duration "1d""#
    );
}

#[test]
fn duration_string_prints_zero_without_a_unit() {
    assert_eq!(duration_string(Duration::ZERO), "0s");
}

#[test]
fn duration_string_picks_the_largest_sub_second_unit() {
    assert_eq!(duration_string(Duration::from_nanos(1)), "1ns");
    assert_eq!(duration_string(Duration::from_nanos(999)), "999ns");
    assert_eq!(duration_string(Duration::from_nanos(1_000)), "1\u{00b5}s");
    assert_eq!(duration_string(Duration::from_nanos(1_500)), "1.5\u{00b5}s");
    assert_eq!(duration_string(Duration::from_nanos(999_999)), "999.999\u{00b5}s");
    assert_eq!(duration_string(Duration::from_nanos(1_000_000)), "1ms");
    assert_eq!(duration_string(Duration::from_nanos(1_000_500)), "1.0005ms");
}

#[test]
fn duration_string_groups_hours_minutes_and_seconds() {
    assert_eq!(duration_string(Duration::from_secs(1)), "1s");
    assert_eq!(duration_string(Duration::from_secs(90)), "1m30s");
    assert_eq!(duration_string(Duration::from_secs(3_661)), "1h1m1s");
    assert_eq!(duration_string(Duration::from_secs(3_600)), "1h0m0s");
    assert_eq!(duration_string(Duration::from_nanos(1_500_000_000)), "1.5s");
    assert_eq!(duration_string(Duration::from_nanos(259_380_500_000_000)), "72h3m0.5s");
}

#[test]
fn a_whole_number_of_units_is_printed_without_a_fraction() {
    assert_eq!(duration_string(Duration::from_nanos(5)), "5ns");
    assert_eq!(duration_string(Duration::from_secs(2)), "2s");
    assert_eq!(duration_string(Duration::from_secs(3_600)), "1h0m0s");
}

#[test]
fn a_signed_duration_prints_like_the_reference_with_its_sign() {
    assert_eq!(SignedDuration(-5_000_000_000).to_string(), "-5s");
    assert_eq!(format!("{:?}", SignedDuration(1_500_000_000)), "1.5s");
    assert_eq!(SignedDuration::ZERO.to_string(), "0s");
    assert_eq!(SignedDuration(-1_000).to_string(), "-1\u{00b5}s");
}

#[test]
fn a_std_duration_beyond_the_int64_range_becomes_the_largest_one() {
    assert_eq!(SignedDuration::from(Duration::from_secs(5)), SignedDuration(5 * SECOND as i64));
    assert_eq!(SignedDuration::from(Duration::ZERO), SignedDuration::ZERO);
    assert_eq!(SignedDuration::from(Duration::new(u64::MAX, 0)), SignedDuration::MAX);
}

#[test]
fn the_number_forms_report_the_same_instant() {
    assert_eq!(SignedDuration(1_000_000_000).as_nanos(), 1_000_000_000);
    assert_eq!(SignedDuration(1_500_000_000).as_secs_f64(), 1.5);
    assert_eq!(SignedDuration(-1_500_000_000).as_secs_f64(), -1.5);
    assert_eq!(SignedDuration::ZERO.as_secs_f64(), 0.0);
}

#[test]
fn abs_makes_the_sign_disappear_and_keeps_the_extreme() {
    assert_eq!(SignedDuration(5).abs(), SignedDuration(5));
    assert_eq!(SignedDuration(-5).abs(), SignedDuration(5));
    assert_eq!(SignedDuration::MIN.abs(), SignedDuration::MAX);
    assert_eq!(SignedDuration::ZERO.abs(), SignedDuration::ZERO);
}

#[test]
fn truncate_rounds_towards_zero_and_ignores_a_unit_that_is_not_positive() {
    assert_eq!(SignedDuration(5).truncate(SignedDuration(3)), SignedDuration(3));
    assert_eq!(SignedDuration(-5).truncate(SignedDuration(3)), SignedDuration(-3));
    assert_eq!(SignedDuration(5).truncate(SignedDuration::ZERO), SignedDuration(5));
    assert_eq!(SignedDuration(5).truncate(SignedDuration(-3)), SignedDuration(5));
}

#[test]
fn round_goes_to_the_nearest_multiple_and_away_from_zero_at_halves() {
    assert_eq!(SignedDuration(4).round(SignedDuration(3)), SignedDuration(3));
    assert_eq!(SignedDuration(5).round(SignedDuration(3)), SignedDuration(6));
    assert_eq!(SignedDuration(-4).round(SignedDuration(3)), SignedDuration(-3));
    assert_eq!(SignedDuration(-5).round(SignedDuration(3)), SignedDuration(-6));
    assert_eq!(SignedDuration(5).round(SignedDuration::ZERO), SignedDuration(5));
    assert_eq!(SignedDuration(5).round(SignedDuration(-3)), SignedDuration(5));
}

#[test]
fn a_round_that_would_overflow_gives_the_nearest_extreme() {
    assert_eq!(SignedDuration::MAX.round(SignedDuration(4)), SignedDuration::MAX);
    assert_eq!(SignedDuration::MIN.round(SignedDuration(5)), SignedDuration::MIN);
}

#[test]
fn the_sign_decides_what_a_std_consumer_sees() {
    assert!(SignedDuration(-1).is_negative());
    assert!(!SignedDuration::ZERO.is_negative());
    assert_eq!(SignedDuration(-1_000).to_std(), Duration::ZERO);
    assert_eq!(SignedDuration::ZERO.to_std(), Duration::ZERO);
    assert_eq!(SignedDuration(1_000).to_std(), Duration::from_micros(1));
    assert_eq!(SignedDuration(-1_000).to_std_deadline(), Duration::from_nanos(1));
    assert_eq!(SignedDuration::ZERO.to_std_deadline(), Duration::ZERO);
    assert_eq!(SignedDuration(1_000).to_std_deadline(), Duration::from_micros(1));
}

#[test]
fn parse_signed_duration_keeps_the_sign_and_the_reference_errors() {
    assert_eq!(parse_signed_duration("-5s").unwrap(), SignedDuration(-5_000_000_000));
    assert_eq!(parse_signed_duration("1h2m3.5s").unwrap(), SignedDuration(3_723_500_000_000));
    assert_eq!(
        parse_signed_duration("bad").unwrap_err().to_string(),
        r#"time: invalid duration "bad""#
    );
}

#[test]
fn a_signed_duration_serdes_as_the_bare_nanosecond_count() {
    assert_eq!(serde_json::to_string(&SignedDuration(1_500)).unwrap(), "1500");
    assert_eq!(serde_json::from_str::<SignedDuration>("-1500").unwrap(), SignedDuration(-1500));
}

