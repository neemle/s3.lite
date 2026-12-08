//! The shared the reference duration parser with the `d` / `w` extension and the two quoting flavours of its
//! error texts.
use s3lite_time::duration_syntax::{parse_duration_wire, quote, LIMIT_INT64, LIMIT_STD};
use s3lite_time::{parse_duration, parse_duration_nanos, parse_signed_duration};

const DAY: i64 = 86_400 * 1_000_000_000;

fn extended(text: &str) -> Result<i64, String> {
    parse_duration_wire(text, LIMIT_INT64, true, "")
}

fn standard(text: &str) -> Result<i64, String> {
    parse_duration_wire(text, LIMIT_STD, false, "time: ")
}

#[test]
fn days_and_weeks_exist_only_in_the_extended_syntax() {
    assert_eq!(extended("1d"), Ok(DAY));
    assert_eq!(extended("1w2d3h"), Ok(9 * DAY + 3 * 3_600_000_000_000));
    assert_eq!(extended("-1.5d"), Ok(-(DAY + DAY / 2)));
    assert_eq!(standard("1d"), Err("time: unknown unit \"d\" in duration \"1d\"".to_string()));
    assert_eq!(extended("1x"), Err("unknown unit \"x\" in duration \"1x\"".to_string()));
}

#[test]
fn the_two_limits_differ_at_the_int64_edge() {
    assert_eq!(standard("-9223372036854775808ns"), Ok(i64::MIN));
    assert_eq!(extended("-9223372036854775808ns"), Err("invalid duration \"-9223372036854775808ns\"".to_string()));
    assert_eq!(extended("9223372036854775807ns"), Ok(i64::MAX));
    assert_eq!(standard("9223372036854775808ns"), Err("time: invalid duration \"9223372036854775808ns\"".to_string()));
}

fn assert_zero_forms_parse() {
    assert_eq!(standard("0"), Ok(0));
    assert_eq!(standard("+0"), Ok(0));
}

fn assert_malformed_numbers_are_rejected() {
    assert_eq!(standard(""), Err("time: invalid duration \"\"".to_string()));
    assert_eq!(standard("-"), Err("time: invalid duration \"-\"".to_string()));
    assert_eq!(standard("1"), Err("time: missing unit in duration \"1\"".to_string()));
    assert_eq!(standard(".s"), Err("time: invalid duration \".s\"".to_string()));
    assert_eq!(standard("s"), Err("time: invalid duration \"s\"".to_string()));
}

fn assert_odd_but_valid_forms_parse() {
    assert_eq!(standard("1.s"), Ok(1_000_000_000));
    assert_eq!(standard(".5s"), Ok(500_000_000));
    assert_eq!(standard("1h30m"), Ok(5_400_000_000_000));
    assert_eq!(standard("1\u{b5}s"), Ok(1_000));
    assert_eq!(standard("1\u{3bc}s"), Ok(1_000));
}

#[test]
fn malformed_numbers_and_units() {
    assert_zero_forms_parse();
    assert_malformed_numbers_are_rejected();
    assert_odd_but_valid_forms_parse();
}

#[test]
fn overflow_of_the_integer_part_the_unit_product_and_the_sum() {
    assert!(standard("99999999999999999999s").is_err(), "the digits alone overflow");
    assert!(standard("9223372036854775807h").is_err(), "digits times unit overflow");
    assert!(standard("2562047h47m16.854775807s").is_ok());
    assert!(standard("2562047h47m16.854775808s").is_err(), "the sum of the components overflows");
    assert!(standard("9223372036854775807ns1ns").is_err());
}

#[test]
fn fraction_digits_beyond_the_precision_are_dropped_and_a_huge_fraction_overflows() {
    assert_eq!(standard("0.123456789012345678901234567890s"), Ok(123_456_789));
    assert!(standard("9223372036854775807.99999999999999999999h").is_err());
    assert!(standard("0.9223372036854775809s").is_ok(), "the accumulated fraction stops at the limit");
}

#[test]
fn error_texts_quote_like_the_reference_package_that_wrote_them() {
    // time.quote writes every byte of a non-ASCII rune as \xNN, strconv.Quote keeps the rune
    assert_eq!(standard("1\u{e9}"), Err(r#"time: unknown unit "\xc3\xa9" in duration "1\xc3\xa9""#.to_string()));
    assert_eq!(extended("1\u{e9}"), Err("unknown unit \"\u{e9}\" in duration \"1\u{e9}\"".to_string()));
    assert_eq!(standard("1\"\\\u{1}"), Err(r#"time: unknown unit "\"\\\x01" in duration "1\"\\\x01""#.to_string()));
    let controls = "\"\\\u{7}\u{8}\u{c}\n\r\t\u{b}\u{1}\u{7f}\u{85}x";
    assert_eq!(quote(controls), r#""\"\\\a\b\f\n\r\t\v\x01\x7f\u0085x""#);
}

#[test]
fn the_std_wrappers() {
    assert_eq!(parse_duration_nanos("1m").unwrap(), 60_000_000_000);
    assert_eq!(parse_duration_nanos("-1m").unwrap(), -60_000_000_000);
    assert_eq!(parse_duration("1m").unwrap(), std::time::Duration::from_secs(60));
    assert_eq!(parse_duration("-1m").unwrap_err().to_string(), "time: negative duration \"-1m\" is not representable");
    assert_eq!(parse_duration("zzz").unwrap_err().to_string(), "time: invalid duration \"zzz\"");
    assert_eq!(parse_signed_duration("1x").unwrap_err().to_string(), "time: unknown unit \"x\" in duration \"1x\"");
}
