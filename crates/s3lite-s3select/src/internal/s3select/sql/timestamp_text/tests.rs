use super::*;

const LAST_LAYOUT: &str = "2006-01-02T15:04:05.999999999Z07:00";

fn rfc3339(text: &str) -> String {
    parse_sql_timestamp(text).unwrap().to_rfc3339_opts(chrono::SecondsFormat::AutoSi, false)
}

fn failure(text: &str) -> String {
    parse_sql_timestamp(text).unwrap_err().to_string()
}

fn cannot_parse(value: &str, rest: &str, element: &str) -> String {
    format!("parsing time \"{value}\" as \"{LAST_LAYOUT}\": cannot parse \"{rest}\" as \"{element}\"")
}

#[test]
fn every_layout_reads_what_it_names_and_defaults_the_rest() {
    assert_eq!(rfc3339("2020T"), "2020-01-01T00:00:00+00:00");
    assert_eq!(rfc3339("2020-02T"), "2020-02-01T00:00:00+00:00");
    assert_eq!(rfc3339("2020-02-29T"), "2020-02-29T00:00:00+00:00");
    assert_eq!(rfc3339("2020-01-02T03:04Z"), "2020-01-02T03:04:00+00:00");
    assert_eq!(rfc3339("2020-01-02T03:04:05Z"), "2020-01-02T03:04:05+00:00");
    assert_eq!(rfc3339("2020-01-02T03:04:05.123456789Z"), "2020-01-02T03:04:05.123456789+00:00");
}

#[test]
fn the_zone_offset_is_kept_and_applied() {
    let time = parse_sql_timestamp("2020-01-02T03:04+05:30").unwrap();
    assert_eq!(time.offset().local_minus_utc(), 19800);
    assert_eq!(time.to_rfc3339(), "2020-01-02T03:04:00+05:30");
    assert_eq!(time.timestamp(), 1_577_914_440);
    let west = parse_sql_timestamp("2020-02-29T23:59:59-08:00").unwrap();
    assert_eq!(west.offset().local_minus_utc(), -28800);
    assert_eq!(west.to_rfc3339(), "2020-02-29T23:59:59-08:00");
}

#[test]
fn fractions_accept_a_comma_any_number_of_digits_and_keep_nine() {
    assert_eq!(rfc3339("2020-01-02T03:04:05,25Z"), "2020-01-02T03:04:05.250+00:00");
    assert_eq!(rfc3339("2020-01-02T03:04:05.5+05:30"), "2020-01-02T03:04:05.500+05:30");
    assert_eq!(rfc3339("2020-01-02T03:04:05.1234567890123Z"), "2020-01-02T03:04:05.123456789+00:00");
}

#[test]
fn a_separator_without_digits_is_not_a_fraction() {
    assert_eq!(failure("2020-01-02T03:04:05.Z"), cannot_parse("2020-01-02T03:04:05.Z", ".Z", "Z07:00"));
    assert_eq!(failure("2020-01-02T03:04:05."), cannot_parse("2020-01-02T03:04:05.", ".", "Z07:00"));
}

#[test]
fn the_error_is_the_one_of_the_last_layout() {
    assert_eq!(failure(""), cannot_parse("", "", "2006"));
    assert_eq!(failure("x"), cannot_parse("x", "x", "2006"));
    assert_eq!(failure("2020-01-02"), cannot_parse("2020-01-02", "", "T"));
    assert_eq!(failure("2020/01/02T00:00:00Z"), cannot_parse("2020/01/02T00:00:00Z", "/01/02T00:00:00Z", "-"));
    assert_eq!(failure("2020-1-02T00:00:00Z"), cannot_parse("2020-1-02T00:00:00Z", "1-02T00:00:00Z", "01"));
    assert_eq!(failure("2020-01-2T00:00:00Z"), cannot_parse("2020-01-2T00:00:00Z", "2T00:00:00Z", "02"));
}

#[test]
fn the_error_of_the_last_layout_names_the_time_field_that_fails() {
    assert_eq!(failure("2020-01-02T3:04:05Z"), cannot_parse("2020-01-02T3:04:05Z", "3:04:05Z", "15"));
    assert_eq!(failure("2020-01-02T03:4:05Z"), cannot_parse("2020-01-02T03:4:05Z", "4:05Z", "04"));
    assert_eq!(failure("2020-01-02T03:04:5Z"), cannot_parse("2020-01-02T03:04:5Z", "5Z", "05"));
    assert_eq!(failure("2020-01-02T03:04:05"), cannot_parse("2020-01-02T03:04:05", "", "Z07:00"));
}

#[test]
fn zone_errors_quote_the_zone_from_its_sign() {
    assert_eq!(failure("2020-01-02T03:04:05+0530"), cannot_parse("2020-01-02T03:04:05+0530", "+0530", "Z07:00"));
    assert_eq!(failure("2020-01-02T03:04:05+5:30"), cannot_parse("2020-01-02T03:04:05+5:30", "+5:30", "Z07:00"));
    assert_eq!(failure("2020-01-02T03:04:05+05:3"), cannot_parse("2020-01-02T03:04:05+05:3", "+05:3", "Z07:00"));
    assert_eq!(failure("2020-01-02T03:04:05 05:30"), cannot_parse("2020-01-02T03:04:05 05:30", " 05:30", "Z07:00"));
}

#[test]
fn values_out_of_range_are_named() {
    let out_of_range = |value: &str, what: &str| format!("parsing time \"{value}\": {what} out of range");
    assert_eq!(failure("2020-13-01T00:00:00Z"), out_of_range("2020-13-01T00:00:00Z", "month"));
    assert_eq!(failure("2020-00-01T00:00:00Z"), out_of_range("2020-00-01T00:00:00Z", "month"));
    assert_eq!(failure("2020-02-30T00:00:00Z"), out_of_range("2020-02-30T00:00:00Z", "day"));
    assert_eq!(failure("2021-02-29T00:00:00Z"), out_of_range("2021-02-29T00:00:00Z", "day"));
    assert_eq!(failure("2020-01-00T00:00:00Z"), out_of_range("2020-01-00T00:00:00Z", "day"));
}

#[test]
fn time_values_out_of_range_are_named() {
    let out_of_range = |value: &str, what: &str| format!("parsing time \"{value}\": {what} out of range");
    assert_eq!(failure("2020-01-02T24:00:00Z"), out_of_range("2020-01-02T24:00:00Z", "hour"));
    assert_eq!(failure("2020-01-02T03:60:00Z"), out_of_range("2020-01-02T03:60:00Z", "minute"));
    assert_eq!(failure("2020-01-02T03:04:60Z"), out_of_range("2020-01-02T03:04:60Z", "second"));
    assert_eq!(failure("2020-01-02T03:04:05+25:00"), "parsing time \"2020-01-02T03:04:05+25:00\": time zone offset out of range");
    assert_eq!(failure("2020-01-02T03:04:05+00:61"), "parsing time \"2020-01-02T03:04:05+00:61\": time zone offset out of range");
}

#[test]
fn an_offset_of_a_day_or_more_cannot_be_represented() {
    assert_eq!(failure("2020-01-02T03:04:05+24:30"), "zone offset out of range");
    assert_eq!(failure("2020-01-02T03:04:05-24:00"), "zone offset out of range");
}

#[test]
fn text_after_the_value_is_extra() {
    assert_eq!(failure("2020-01-02T03:04:05Zjunk"), "parsing time \"2020-01-02T03:04:05Zjunk\": extra text: \"junk\"");
    assert_eq!(failure("2020T "), cannot_parse("2020T ", "T ", "-"));
}

#[test]
fn quoting_follows_reference() {
    assert_eq!(failure("x\"y\\"), cannot_parse("x\\\"y\\\\", "x\\\"y\\\\", "2006"));
    assert_eq!(failure("\u{e9}"), cannot_parse("\\xc3\\xa9", "\\xc3\\xa9", "2006"));
    assert_eq!(failure("a\nb"), cannot_parse("a\\x0ab", "a\\x0ab", "2006"));
}

#[test]
fn each_timestamp_is_written_with_the_shortest_layout_that_keeps_it() {
    let written = |text: &str| format_sql_timestamp(parse_sql_timestamp(text).unwrap());
    assert_eq!(written("2020-01-01T00:00:00Z"), "2020T");
    assert_eq!(written("2020-02-01T"), "2020-02T");
    assert_eq!(written("2020-01-03T"), "2020-01-03T");
    assert_eq!(written("2020-01-01T03:04Z"), "2020-01-01T03:04Z");
    assert_eq!(written("2020-01-01T00:00+01:00"), "2020-01-01T00:00+01:00");
    assert_eq!(written("2020-01-01T00:00-08:30"), "2020-01-01T00:00-08:30");
    assert_eq!(written("2020-01-01T00:00:05Z"), "2020-01-01T00:00:05Z");
    assert_eq!(written("2020-01-01T00:00:00.5Z"), "2020-01-01T00:00:00.5Z");
    assert_eq!(written("2020-01-01T00:00:00.123456789Z"), "2020-01-01T00:00:00.123456789Z");
}
