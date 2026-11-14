//! PORT OF go-src/internal/amztime/iso8601_time.go (59 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use chrono::{DateTime, Utc, NaiveDateTime, TimeZone};

// Copyright (c) 2015-2022 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
// (GNU AGPLv3, see original source header)

// RFC3339 a subset of the ISO8601 timestamp format. e.g 2014-04-29T18:30:38Z
// Reply date format with millisecond precision.
// TODO(port): Go layout "2006-01-02T15:04:05.000Z" mapped to chrono format
pub const iso8601TimeFormat: &str = "%Y-%m-%dT%H:%M:%S%.3fZ";
// Reply date format with nanosecond precision.
pub const iso8601TimeFormatLong: &str = "%Y-%m-%dT%H:%M:%S%.6fZ";

/// ISO8601Format converts time 't' into ISO8601 time format expected in AWS S3 spec.
///
/// This function is needed to avoid a Go's float64 precision bug, where Go avoids
/// padding the extra '0' before the timezone.
pub fn ISO8601Format(t: crate::domain::kernel::gotime::Time) -> String {
    let mut value = t.format(iso8601TimeFormat).to_string();
    // Go compares len(value) with len(layout); chrono always pads, kept for 1:1 structure.
    if value.len() < "2006-01-02T15:04:05.000Z".len() {
        value = t.format(&iso8601TimeFormat[..iso8601TimeFormat.len() - 1]).to_string();
        // Pad necessary zeroes to full-fill the iso8601TimeFormat
        let n = ("2006-01-02T15:04:05.000Z".len() - 1).saturating_sub(value.len());
        return value + &"0".repeat(n) + "Z";
    }
    value
}

/// ISO8601Parse parses ISO8601 date string
pub fn ISO8601Parse(iso8601: &str) -> Result<crate::domain::kernel::gotime::Time> {
    let mut err: Option<Error> = None;
    for layout in [iso8601TimeFormat, iso8601TimeFormatLong] {
        match NaiveDateTime::parse_from_str(iso8601, layout) {
            Ok(t) => return Ok(crate::domain::kernel::gotime::Time(Utc.from_utc_datetime(&t))),
            Err(e) => err = Some(e.into()),
        }
    }
    // time.RFC3339
    match DateTime::parse_from_rfc3339(iso8601) {
        Ok(t) => return Ok(crate::domain::kernel::gotime::Time(t.with_timezone(&Utc))),
        Err(e) => err = Some(e.into()),
    }
    Err(err.unwrap())
}
