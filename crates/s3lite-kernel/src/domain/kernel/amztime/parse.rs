//! PORT OF go-src/internal/amztime/parse.go (82 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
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
pub const amzDateFormats: &[&str] = &[
    "%Y%m%dT%H%M%SZ",
    "%a, %d %b %Y %H:%M:%S %Z", // time.RFC1123
    "%a, %d %b %Y %H:%M:%S %z", // time.RFC1123Z
                                // Add new AMZ date formats here.
];

/// ErrMalformedDate always returned for dates that cannot be parsed.
pub static ErrMalformedDate: s3lite_gostd::vendor::errors::SentinelErr =
    s3lite_gostd::vendor::errors::SentinelErr::new("malformed date");

/// strip_weekday drops a leading "Mon, " the way Go's time.Parse treats the "Mon" layout element:
/// the name must be a valid abbreviated weekday but is never checked against the date.
fn strip_weekday(s: &str) -> Option<&str> {
    const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    let day = s.get(..3)?;
    let rest = &s[3..]; // the boundary at 3 was just checked
    if !DAYS.contains(&day) {
        return None;
    }
    rest.strip_prefix(", ")
}

fn parse_layout(layout: &str, s: &str) -> Option<crate::domain::kernel::gotime::Time> {
    let (layout, s) = match layout.strip_prefix("%a, ") {
        Some(l) => (l, strip_weekday(s)?),
        None => (layout, s),
    };
    // "%Z" names a zone abbreviation (GMT, UTC, PST); chrono would skip a numeric offset like "+0200" there and
    // read the wall clock as UTC, so numeric zones are left to the "%z" layout.
    if layout.contains("%Z") && !s.rsplit(' ').next().is_some_and(|z| !z.is_empty() && z.chars().all(|c| c.is_ascii_alphabetic())) {
        return None;
    }
    // a naive parse reads (and then drops) a "%z" offset, which would keep the wall clock of a non-UTC time
    if !layout.contains("%z") {
        if let Ok(t) = NaiveDateTime::parse_from_str(s, layout) {
            return Some(crate::domain::kernel::gotime::Time(Utc.from_utc_datetime(&t)));
        }
    }
    if let Ok(t) = DateTime::parse_from_str(s, layout) {
        return Some(crate::domain::kernel::gotime::Time(t.with_timezone(&Utc)));
    }
    // chrono does not parse "%Z" names; fall back to RFC2822 for textual zones
    if layout.contains("%Z") {
        if let Ok(t) = DateTime::parse_from_rfc2822(s) {
            return Some(crate::domain::kernel::gotime::Time(t.with_timezone(&Utc)));
        }
    }
    None
}

/// Parse parses date string via supported amz date formats.
pub fn Parse(amzDateStr: &str) -> Result<crate::domain::kernel::gotime::Time> {
    for dateFormat in amzDateFormats {
        if let Some(amzDate) = parse_layout(dateFormat, amzDateStr) {
            return Ok(amzDate);
        }
    }
    Err(anyhow!("malformed date"))
}

/// http.TimeFormat is "Mon, 02 Jan 2006 15:04:05 GMT"
pub const http_TimeFormat: &str = "%a, %d %b %Y %H:%M:%S GMT";

pub const httpTimeFormats: &[&str] = &[
    // Do not change this order, http time format dates
    // are usually in http.TimeFormat however there are
    // situations where for example aws-sdk-java doesn't
    // send the correct format.
    http_TimeFormat,
    "%a, %e %b %Y %H:%M:%S GMT", // "Mon, 2 Jan 2006 15:04:05 GMT"
];

/// ParseHeader parses http.TimeFormat with an acceptable
/// extension for http.TimeFormat - return time might be zero
/// if the timeStr is invalid.
pub fn ParseHeader(timeStr: &str) -> Result<crate::domain::kernel::gotime::Time> {
    // every layout of httpTimeFormats starts with the "%a, " weekday element
    if let Some(rest) = strip_weekday(timeStr) {
        for dateFormat in httpTimeFormats {
            let layout = dateFormat.strip_prefix("%a, ").unwrap_or(dateFormat);
            if let Ok(t) = NaiveDateTime::parse_from_str(rest, layout) {
                return Ok(crate::domain::kernel::gotime::Time(Utc.from_utc_datetime(&t)));
            }
        }
    }
    Err(anyhow!("malformed date"))
}

/// ParseReplicationTS parse http.TimeFormat first
/// will try time.RFC3339Nano when parse http.TimeFormat failed
pub fn ParseReplicationTS(str: &str) -> Result<crate::domain::kernel::gotime::Time> {
    let http = strip_weekday(str)
        .and_then(|rest| NaiveDateTime::parse_from_str(rest, &http_TimeFormat["%a, ".len()..]).ok());
    match http {
        Some(tm) => Ok(crate::domain::kernel::gotime::Time(Utc.from_utc_datetime(&tm))),
        None => {
            let tm = DateTime::parse_from_rfc3339(str)?;
            Ok(crate::domain::kernel::gotime::Time(tm.with_timezone(&Utc)))
        }
    }
}
