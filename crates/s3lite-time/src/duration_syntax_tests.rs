//! Unit tests of the exact Go `time.ParseDuration` port: the digits it consumes, the units it accepts,
//! the overflow rules of both limits and the two flavours of its error texts.

use super::{parse_duration_wire, quote, time_quote, LIMIT_INT64, LIMIT_STD};

const MICRO: i64 = 1_000;
const MILLI: i64 = 1_000_000;
const SECOND: i64 = 1_000_000_000;
const MINUTE: i64 = 60 * SECOND;
const HOUR: i64 = 3600 * SECOND;
const DAY: i64 = 24 * HOUR;

/// std `time.ParseDuration`: the uint64 limit, no extra units, the "time: " prefix.
fn std_parse(text: &str) -> Result<i64, String> {
    parse_duration_wire(text, LIMIT_STD, false, "time: ")
}

/// The pkg/xtime copy: the int64 limit, the `d` / `w` units and strconv.Quote in its errors.
fn xtime_parse(text: &str) -> Result<i64, String> {
    parse_duration_wire(text, LIMIT_INT64, true, "")
}

#[test]
fn every_std_unit_scales_to_nanoseconds() {
    assert_eq!(std_parse("1ns"), Ok(1));
    assert_eq!(std_parse("1us"), Ok(MICRO));
    assert_eq!(std_parse("1\u{00b5}s"), Ok(MICRO));
    assert_eq!(std_parse("1\u{03bc}s"), Ok(MICRO));
    assert_eq!(std_parse("1ms"), Ok(MILLI));
    assert_eq!(std_parse("1s"), Ok(SECOND));
    assert_eq!(std_parse("1m"), Ok(MINUTE));
    assert_eq!(std_parse("1h"), Ok(HOUR));
}

#[test]
fn the_extended_flavour_knows_days_and_weeks_and_still_refuses_the_rest() {
    assert_eq!(xtime_parse("1d"), Ok(DAY));
    assert_eq!(xtime_parse("1w"), Ok(7 * DAY));
    assert_eq!(xtime_parse("1d12h"), Ok(DAY + 12 * HOUR));
    assert_eq!(xtime_parse("5x"), Err(r#"unknown unit "x" in duration "5x""#.to_string()));
}

#[test]
fn the_std_flavour_refuses_days_and_weeks() {
    assert_eq!(std_parse("1d"), Err(r#"time: unknown unit "d" in duration "1d""#.to_string()));
}

#[test]
fn components_add_in_the_order_they_appear() {
    assert_eq!(std_parse("1h2m3s"), Ok(HOUR + 2 * MINUTE + 3 * SECOND));
    assert_eq!(std_parse("1h2m3.5s"), Ok(HOUR + 2 * MINUTE + 3_500 * MILLI));
    assert_eq!(std_parse("1.5h"), Ok(5_400 * SECOND));
    assert_eq!(std_parse("0.1h"), Ok(360 * SECOND));
    assert_eq!(std_parse(".5s"), Ok(500 * MILLI));
}

#[test]
fn a_lone_zero_is_zero_whatever_the_sign() {
    assert_eq!(std_parse("0"), Ok(0));
    assert_eq!(std_parse("-0"), Ok(0));
    assert_eq!(std_parse("+0"), Ok(0));
    assert_eq!(std_parse("0s"), Ok(0));
}

#[test]
fn the_sign_is_optional_and_a_plus_is_accepted() {
    assert_eq!(std_parse("+5s"), Ok(5 * SECOND));
    assert_eq!(std_parse("-5s"), Ok(-5 * SECOND));
    assert_eq!(xtime_parse("-1d"), Ok(-DAY));
}

#[test]
fn an_empty_text_or_a_bare_sign_is_invalid() {
    assert_eq!(std_parse(""), Err(r#"time: invalid duration """#.to_string()));
    assert_eq!(std_parse("-"), Err(r#"time: invalid duration "-""#.to_string()));
    assert_eq!(std_parse("+"), Err(r#"time: invalid duration "+""#.to_string()));
}

#[test]
fn a_number_must_start_with_a_digit_or_a_period() {
    assert_eq!(std_parse("s"), Err(r#"time: invalid duration "s""#.to_string()));
    assert_eq!(std_parse("-x"), Err(r#"time: invalid duration "-x""#.to_string()));
    assert_eq!(std_parse(" x"), Err(r#"time: invalid duration " x""#.to_string()));
}

#[test]
fn a_number_without_a_unit_reports_a_missing_unit() {
    assert_eq!(std_parse("5"), Err(r#"time: missing unit in duration "5""#.to_string()));
    assert_eq!(std_parse("-1.5"), Err(r#"time: missing unit in duration "-1.5""#.to_string()));
    assert_eq!(std_parse("1h2"), Err(r#"time: missing unit in duration "1h2""#.to_string()));
}

#[test]
fn a_period_without_digits_on_either_side_is_invalid() {
    assert_eq!(std_parse(".s"), Err(r#"time: invalid duration ".s""#.to_string()));
    assert_eq!(std_parse("-.s"), Err(r#"time: invalid duration "-.s""#.to_string()));
    assert_eq!(std_parse("1.5.5s"), Err(r#"time: missing unit in duration "1.5.5s""#.to_string()));
}

#[test]
fn an_unknown_unit_is_named_in_the_error() {
    assert_eq!(std_parse("5x"), Err(r#"time: unknown unit "x" in duration "5x""#.to_string()));
    assert_eq!(std_parse("5x2s"), Err(r#"time: unknown unit "x" in duration "5x2s""#.to_string()));
    // the unit runs to the next digit or period, so the spaces of "1h x" belong to it
    assert_eq!(std_parse("1h x"), Err(r#"time: unknown unit "h x" in duration "1h x""#.to_string()));
}

#[test]
fn the_std_limit_holds_the_negative_int64_extreme() {
    assert_eq!(std_parse("-9223372036854775808ns"), Ok(i64::MIN));
}

#[test]
fn the_same_magnitude_without_a_sign_is_refused() {
    assert_eq!(std_parse("9223372036854775808ns"), Err(r#"time: invalid duration "9223372036854775808ns""#.to_string()));
}

#[test]
fn the_int64_limit_refuses_the_magnitude_the_std_limit_reads() {
    assert_eq!(xtime_parse("9223372036854775807ns"), Ok(i64::MAX));
    assert_eq!(xtime_parse("9223372036854775808ns"), Err(r#"invalid duration "9223372036854775808ns""#.to_string()));
}

#[test]
fn a_number_beyond_the_limit_overflows_while_it_is_read() {
    // the accumulator has already passed limit/10 before the last digit is read
    assert_eq!(std_parse("9223372036854775810ns"), Err(r#"time: invalid duration "9223372036854775810ns""#.to_string()));
    // here it is the product with the last digit that passes the limit
    assert_eq!(std_parse("9223372036854775809ns"), Err(r#"time: invalid duration "9223372036854775809ns""#.to_string()));
}

#[test]
fn the_sum_of_components_may_not_pass_the_limit() {
    assert_eq!(xtime_parse("9223372036854775807ns1ns"), Err(r#"invalid duration "9223372036854775807ns1ns""#.to_string()));
}

#[test]
fn a_unit_multiplication_that_passes_the_limit_is_refused() {
    assert_eq!(std_parse("10000000000000h"), Err(r#"time: invalid duration "10000000000000h""#.to_string()));
}

#[test]
fn a_fraction_that_pushes_the_component_over_the_limit_is_refused() {
    assert_eq!(std_parse("2562047.999999h"), Err(r#"time: invalid duration "2562047.999999h""#.to_string()));
}

#[test]
fn digits_beyond_the_precision_stop_counting() {
    assert_eq!(std_parse(".1234567890123456789012s"), Ok(123_456_789));
}

#[test]
fn a_fraction_at_the_limit_stops_counting_too() {
    assert_eq!(std_parse(".9223372036854775809s"), Ok(922_337_203));
}

#[test]
fn the_std_flavour_writes_a_non_ascii_rune_as_its_bytes() {
    assert_eq!(
        std_parse("1\u{00e9}x"),
        Err(r#"time: unknown unit "\xc3\xa9x" in duration "1\xc3\xa9x""#.to_string())
    );
}

#[test]
fn the_xtime_flavour_keeps_the_rune_and_names_no_prefix() {
    assert_eq!(
        xtime_parse("1\u{00e9}x"),
        Err("unknown unit \"\u{00e9}x\" in duration \"1\u{00e9}x\"".to_string())
    );
}

#[test]
fn quote_writes_the_strconv_escapes() {
    assert_eq!(quote("plain"), "\"plain\"");
    assert_eq!(quote("a\"b\\c"), "\"a\\\"b\\\\c\"");
    assert_eq!(quote("\u{7}\u{8}\u{c}\n\r\t\u{b}"), "\"\\a\\b\\f\\n\\r\\t\\v\"");
    assert_eq!(quote("\u{1}\u{7f}"), "\"\\x01\\x7f\"");
    assert_eq!(quote("\u{85}"), "\"\\u0085\"");
    assert_eq!(quote("\u{00e9}"), "\"\u{00e9}\"");
}

#[test]
fn time_quote_escapes_every_byte_of_a_non_ascii_rune_and_every_control() {
    assert_eq!(time_quote("plain"), "\"plain\"");
    assert_eq!(time_quote("a\"b\\c"), "\"a\\\"b\\\\c\"");
    assert_eq!(time_quote("\u{00e9}"), "\"\\xc3\\xa9\"");
    assert_eq!(time_quote("\u{1}"), "\"\\x01\"");
}

