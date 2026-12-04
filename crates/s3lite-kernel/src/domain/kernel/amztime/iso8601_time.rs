//! PORT OF go-src/internal/amztime/iso8601_time.go (59 lines)
#![warn(unused_must_use)]
use anyhow::anyhow;
use s3lite_time::Timestamp;
use crate::prelude::Result;
use chrono::{DateTime, NaiveDateTime, TimeZone, Utc};

// Copyright (c) 2015-2022 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
// (GNU AGPLv3, see original source header)

// RFC3339 a subset of the ISO8601 timestamp format. e.g 2014-04-29T18:30:38Z
// Reply date format with millisecond precision.
// TODO(port): Go layout "2006-01-02T15:04:05.000Z" mapped to chrono format
pub const ISO8601_TIME_FORMAT: &str = "%Y-%m-%dT%H:%M:%S%.3fZ";
// Reply date format with nanosecond precision.
pub const ISO8601_TIME_FORMAT_LONG: &str = "%Y-%m-%dT%H:%M:%S%.6fZ";

/// ISO8601Format converts time 't' into ISO8601 time format expected in AWS S3 spec.
///
/// This function is needed to avoid a Go's float64 precision bug, where Go avoids
/// padding the extra '0' before the timezone.
pub fn iso8601_format(timestamp: Timestamp) -> String {
    // chrono pads the fraction to three digits, so the result always has the full layout width
    timestamp.format(ISO8601_TIME_FORMAT).to_string()
}

/// ISO8601Parse parses ISO8601 date string
pub fn iso8601_parse(iso8601: &str) -> Result<Timestamp> {
    for layout in [ISO8601_TIME_FORMAT, ISO8601_TIME_FORMAT_LONG] {
        if let Ok(parsed) = NaiveDateTime::parse_from_str(iso8601, layout)
            && super::parse::printed_as(layout, iso8601, &parsed.format(layout).to_string()) {
                return Ok(Timestamp(Utc.from_utc_datetime(&parsed)));
            }
    }
    // time.RFC3339. chrono reads the "T" separator and the "Z" zone in a way the layout does not
    // write them, so the fallback checks the two bytes the layout names literally.
    let parsed = DateTime::parse_from_rfc3339(iso8601)?;
    if !super::parse::separators_as_rfc3339_writes(iso8601) {
        return Err(anyhow!("malformed date"));
    }
    Ok(Timestamp(parsed.with_timezone(&Utc)))
}
