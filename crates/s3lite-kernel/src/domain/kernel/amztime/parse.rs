//! PORT OF go-src/internal/amztime/parse.go (82 lines)
#![warn(unused_must_use)]
use s3lite_time::Timestamp;
use anyhow::anyhow;
use crate::prelude::Result;
use chrono::{DateTime, NaiveDateTime, TimeZone, Utc};

// Copyright (c) 2015-2022 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
// (GNU AGPLv3, see original source header)

// Package amztime implements AWS specific time parsing and deviations

/// Supported amz date formats.
// Do not change this order, x-amz-date format is usually in
// iso8601Format rest are meant for relaxed handling of other
// odd SDKs that might be out there.
// TODO(port): time.RFC1123 / time.RFC1123Z handled loosely via chrono rfc2822 parser
pub const AMZ_DATE_FORMATS: &[&str] = &[
    "%Y%m%dT%H%M%SZ",
    "%a, %d %b %Y %H:%M:%S %Z", // time.RFC1123
    "%a, %d %b %Y %H:%M:%S %z", // time.RFC1123Z
                                // Add new AMZ date formats here.
];

/// strip_weekday drops a leading "Mon, " the way Go's time.Parse treats the "Mon" layout element:
/// the name must be a valid abbreviated weekday but is never checked against the date.
fn strip_weekday(text: &str) -> Option<&str> {
    const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    let day = text.get(..3)?;
    let rest = &text[3..]; // the boundary at 3 was just checked
    if !DAYS.contains(&day) {
        return None;
    }
    rest.strip_prefix(", ")
}

fn parse_layout(layout: &str, text: &str) -> Option<Timestamp> {
    let (layout, text) = match layout.strip_prefix("%a, ") {
        Some(stripped) => (stripped, strip_weekday(text)?),
        None => (layout, text),
    };
    // "%Z" names a zone abbreviation (GMT, UTC, PST); chrono would skip a numeric offset like "+0200" there and
    // read the wall clock as UTC, so numeric zones are left to the "%z" layout.
    if layout.contains("%Z") && !text.rsplit(' ').next().is_some_and(|z| !z.is_empty() && z.chars().all(|character| character.is_ascii_alphabetic())) {
        return None;
    }
    // chrono cannot print a zone it read without one, so the printed form of a "%Z" layout is
    // compared without the zone token, which the guard above has just checked.
    let (print_layout, body) = match layout.strip_suffix(" %Z") {
        Some(print_layout) => (print_layout, text.rsplit_once(' ').map_or(text, |(body, _)| body)),
        None => (layout, text),
    };
    // a naive parse reads (and then drops) a "%z" offset, which would keep the wall clock of a non-UTC time
    if !layout.contains("%z")
        && let Ok(parsed) = NaiveDateTime::parse_from_str(text, layout)
        && printed_as(print_layout, body, &parsed.format(print_layout).to_string()) {
            return Some(Timestamp(Utc.from_utc_datetime(&parsed)));
        }
    if !layout.contains("%Z")
        && let Ok(parsed) = DateTime::parse_from_str(text, layout)
        && printed_as(layout, text, &parsed.format(layout).to_string()) {
            return Some(Timestamp(parsed.with_timezone(&Utc)));
        }
    // chrono does not parse "%Z" names; fall back to RFC2822 for textual zones
    if layout.contains("%Z")
        && let Ok(parsed) = DateTime::parse_from_rfc2822(text) {
            return Some(Timestamp(parsed.with_timezone(&Utc)));
        }
    None
}

/// The text must be exactly what the layout prints for the value it produced. chrono reads a short
/// field where the layout names a wide one, so "20150830T12360Z" was read as 12:36:00 and
/// "Mon, 03 Aug 15 12:36:00 GMT" as the year 15, while Go's time.Parse takes exactly the digits its
/// layout names. "%e" is the one field the text may print shorter than chrono does: that layout
/// exists for the unpadded day aws-sdk-java sends, and chrono prints the day space padded.
pub(super) fn printed_as(layout: &str, text: &str, printed: &str) -> bool {
    printed == text || (layout.contains("%e") && printed == format!(" {text}"))
}

/// The two bytes the time.RFC3339 layout names literally must be written the way the layout writes
/// them: the separator at byte 10 is an upper-case "T", and a zone that is not an offset is an
/// upper-case "Z". chrono's RFC 3339 parser matches both case-insensitively and takes a space for the
/// separator, so "2014-04-29t18:30:38.000z" and "2014-04-29 18:30:38.000Z" reached a timestamp while
/// Go's time.Parse answers an error for them. Every other part of the shape (the width of each field,
/// the colon of the zone, the trailing input) chrono already reads the way Go reads it.
pub(super) fn separators_as_rfc3339_writes(text: &str) -> bool {
    text.as_bytes().get(10) == Some(&b'T') && !text.ends_with('z')
}

/// Parse parses date string via supported amz date formats.
pub fn parse_text(amz_date_str: &str) -> Result<Timestamp> {
    for date_format in AMZ_DATE_FORMATS {
        if let Some(amz_date) = parse_layout(date_format, amz_date_str) {
            return Ok(amz_date);
        }
    }
    Err(anyhow!("malformed date"))
}

/// http.TimeFormat is "Mon, 02 Jan 2006 15:04:05 GMT"
pub const HTTP_TIME_FORMAT: &str = "%a, %d %b %Y %H:%M:%S GMT";

pub const HTTP_TIME_FORMATS: &[&str] = &[
    // Do not change this order, http time format dates
    // are usually in http.TimeFormat however there are
    // situations where for example aws-sdk-java doesn't
    // send the correct format.
    HTTP_TIME_FORMAT,
    "%a, %e %b %Y %H:%M:%S GMT", // "Mon, 2 Jan 2006 15:04:05 GMT"
];

/// ParseHeader parses http.TimeFormat with an acceptable
/// extension for http.TimeFormat - return time might be zero
/// if the timeStr is invalid.
pub fn parse_header(time_str: &str) -> Result<Timestamp> {
    // every layout of httpTimeFormats starts with the "%a, " weekday element
    if let Some(rest) = strip_weekday(time_str) {
        for date_format in HTTP_TIME_FORMATS {
            let layout = date_format.strip_prefix("%a, ").unwrap_or(date_format);
            if let Ok(parsed) = NaiveDateTime::parse_from_str(rest, layout)
                && printed_as(layout, rest, &parsed.format(layout).to_string()) {
                    return Ok(Timestamp(Utc.from_utc_datetime(&parsed)));
                }
        }
    }
    Err(anyhow!("malformed date"))
}

/// ParseReplicationTS parse http.TimeFormat first
/// will try time.RFC3339Nano when parse http.TimeFormat failed
pub fn parse_replication_ts(str: &str) -> Result<Timestamp> {
    let layout = HTTP_TIME_FORMAT.strip_prefix("%a, ").unwrap_or(HTTP_TIME_FORMAT);
    let http = strip_weekday(str).and_then(|rest| {
        NaiveDateTime::parse_from_str(rest, layout)
            .ok()
            .filter(|parsed| parsed.format(layout).to_string() == rest)
    });
    match http {
        Some(tm) => Ok(Timestamp(Utc.from_utc_datetime(&tm))),
        None => {
            let tm = DateTime::parse_from_rfc3339(str)?;
            if !separators_as_rfc3339_writes(str) {
                return Err(anyhow!("malformed date"));
            }
            Ok(Timestamp(tm.with_timezone(&Utc)))
        }
    }
}
