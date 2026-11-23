//! PORT OF go-src/internal/amztime/parse.go (82 lines)
#![warn(unused_must_use)]
use s3lite_time::Timestamp;
use anyhow::anyhow;
use crate::prelude::Result;
use base64::Engine as _;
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
    // a naive parse reads (and then drops) a "%z" offset, which would keep the wall clock of a non-UTC time
    if !layout.contains("%z")
        && let Ok(parsed) = NaiveDateTime::parse_from_str(text, layout) {
            return Some(Timestamp(Utc.from_utc_datetime(&parsed)));
        }
    if let Ok(parsed) = DateTime::parse_from_str(text, layout) {
        return Some(Timestamp(parsed.with_timezone(&Utc)));
    }
    // chrono does not parse "%Z" names; fall back to RFC2822 for textual zones
    if layout.contains("%Z")
        && let Ok(parsed) = DateTime::parse_from_rfc2822(text) {
            return Some(Timestamp(parsed.with_timezone(&Utc)));
        }
    None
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
            if let Ok(parsed) = NaiveDateTime::parse_from_str(rest, layout) {
                return Ok(Timestamp(Utc.from_utc_datetime(&parsed)));
            }
        }
    }
    Err(anyhow!("malformed date"))
}

/// ParseReplicationTS parse http.TimeFormat first
/// will try time.RFC3339Nano when parse http.TimeFormat failed
pub fn parse_replication_ts(str: &str) -> Result<Timestamp> {
    let http = strip_weekday(str)
        .and_then(|rest| NaiveDateTime::parse_from_str(rest, &HTTP_TIME_FORMAT["%a, ".len()..]).ok());
    match http {
        Some(tm) => Ok(Timestamp(Utc.from_utc_datetime(&tm))),
        None => {
            let tm = DateTime::parse_from_rfc3339(str)?;
            Ok(Timestamp(tm.with_timezone(&Utc)))
        }
    }
}
