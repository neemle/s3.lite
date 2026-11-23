use chrono::{TimeZone, Utc};
use s3lite_kernel::domain::kernel::amztime::{
    AMZ_DATE_FORMATS, HTTP_TIME_FORMAT, HTTP_TIME_FORMATS, ISO8601_TIME_FORMAT,
    ISO8601_TIME_FORMAT_LONG, iso8601_format, iso8601_parse, parse_header, parse_replication_ts,
    parse_text,
};
use base64::Engine as _;
use s3lite_time::Timestamp;

fn timestamp_from((y, mo, day): (i32, u32, u32), (hour, mi, second): (u32, u32, u32)) -> Timestamp {
    Timestamp(Utc.with_ymd_and_hms(y, mo, day, hour, mi, second).unwrap())
}

#[test]
fn iso8601_format_pads_milliseconds_and_ends_with_z() {
    assert_eq!(iso8601_format(timestamp_from((2014, 4, 29), (18, 30, 38))), "2014-04-29T18:30:38.000Z");
    let with_ms = Timestamp(Utc.with_ymd_and_hms(2024, 1, 2, 3, 4, 5).unwrap() + chrono::Duration::milliseconds(7));
    assert_eq!(iso8601_format(with_ms), "2024-01-02T03:04:05.007Z");
}

#[test]
fn iso8601_parse_accepts_millis_micros_and_rfc3339() {
    assert_eq!(iso8601_parse("2014-04-29T18:30:38.000Z").unwrap(), timestamp_from((2014, 4, 29), (18, 30, 38)));
    let micro = iso8601_parse("2014-04-29T18:30:38.123456Z").unwrap();
    assert_eq!(micro.0.timestamp_subsec_micros(), 123_456);
    // RFC3339 with an offset is the third fallback and is converted to UTC.
    assert_eq!(iso8601_parse("2014-04-29T20:30:38+02:00").unwrap(), timestamp_from((2014, 4, 29), (18, 30, 38)));
}

#[test]
fn iso8601_parse_rejects_garbage() {
    assert!(iso8601_parse("").is_err());
    assert!(iso8601_parse("yesterday").is_err());
    assert!(iso8601_parse("2014-13-45T18:30:38.000Z").is_err());
}

#[test]
fn iso8601_roundtrip() {
    let timestamp = timestamp_from((2031, 12, 31), (23, 59, 59));
    assert_eq!(iso8601_parse(&iso8601_format(timestamp)).unwrap(), timestamp);
}

#[test]
fn parse_supports_the_amz_formats_in_order() {
    let want = timestamp_from((2015, 8, 30), (12, 36, 0));
    assert_eq!(parse_text("20150830T123600Z").unwrap(), want);
    assert_eq!(parse_text("Sun, 30 Aug 2015 12:36:00 GMT").unwrap(), want);
    assert_eq!(parse_text("Sun, 30 Aug 2015 12:36:00 +0000").unwrap(), want);
    assert_eq!(parse_text("Sun, 30 Aug 2015 14:36:00 +0200").unwrap(), want);
}

#[test]
fn parse_weekday_name_must_be_valid_but_is_not_checked_against_the_date() {
    // the weekday abbreviation only has to be a real one, it is not compared with the date
    assert_eq!(parse_text("Mon, 30 Aug 2015 12:36:00 GMT").unwrap(), timestamp_from((2015, 8, 30), (12, 36, 0)));
    assert!(parse_text("Xyz, 30 Aug 2015 12:36:00 GMT").is_err());
    // too short for a weekday prefix / missing the ", " separator
    assert!(parse_text("Su").is_err());
    assert!(parse_text("Sun 30 Aug 2015 12:36:00 GMT").is_err());
}

#[test]
fn parse_header_accepts_http_time_format_and_padless_day() {
    let want = timestamp_from((2015, 8, 3), (12, 36, 0));
    assert_eq!(parse_header("Mon, 03 Aug 2015 12:36:00 GMT").unwrap(), want);
    // aws-sdk-java style: day not zero padded
    assert_eq!(parse_header("Mon, 3 Aug 2015 12:36:00 GMT").unwrap(), want);
}

#[test]
fn parse_header_rejects_other_shapes() {
    for bad in ["", "Mon, 03 Aug 2015 12:36:00 UTC", "03 Aug 2015 12:36:00 GMT", "Foo, 03 Aug 2015 12:36:00 GMT", "20150803T123600Z"] {
        assert_eq!(parse_header(bad).unwrap_err().to_string(), "malformed date", "{bad:?}");
    }
}

#[test]
fn parse_replication_ts_prefers_http_time_then_rfc3339() {
    let want = timestamp_from((2015, 8, 3), (12, 36, 0));
    assert_eq!(parse_replication_ts("Mon, 03 Aug 2015 12:36:00 GMT").unwrap(), want);
    assert_eq!(parse_replication_ts("2015-08-03T12:36:00Z").unwrap(), want);
    let nano = parse_replication_ts("2015-08-03T12:36:00.123456789Z").unwrap();
    assert_eq!(nano.0.timestamp_subsec_nanos(), 123_456_789);
    assert!(parse_replication_ts("not a time").is_err());
    // a bad weekday falls through to RFC3339, which fails too
    assert!(parse_replication_ts("Foo, 03 Aug 2015 12:36:00 GMT").is_err());
}

#[test]
fn format_constants_match_the_wire_layouts() {
    assert_eq!(HTTP_TIME_FORMAT, "%a, %d %b %Y %H:%M:%S GMT");
    assert_eq!(HTTP_TIME_FORMATS.len(), 2);
    assert_eq!(AMZ_DATE_FORMATS[0], "%Y%m%dT%H%M%SZ");
    assert_eq!(ISO8601_TIME_FORMAT, "%Y-%m-%dT%H:%M:%S%.3fZ");
    assert_eq!(ISO8601_TIME_FORMAT_LONG, "%Y-%m-%dT%H:%M:%S%.6fZ");
}

#[test]
fn parse_falls_back_to_rfc2822_for_dates_without_seconds() {
    // the strict layouts need seconds; textual zones are then read by the RFC 2822 parser
    assert_eq!(parse_text("Sun, 30 Aug 2015 12:36 GMT").unwrap(), timestamp_from((2015, 8, 30), (12, 36, 0)));
    assert_eq!(parse_text("30 Aug 2015 12:36 +0200").unwrap_err().to_string(), "malformed date", "numeric zones stay strict");
    assert_eq!(parse_text("Sun, 30 Aug 2015 oops GMT").unwrap_err().to_string(), "malformed date");
}
