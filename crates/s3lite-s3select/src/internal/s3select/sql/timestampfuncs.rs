//! PORT OF go-src/internal/s3select/sql/timestampfuncs.go (180 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use chrono::{Datelike, TimeZone, Timelike};

pub(crate) const TIME_PART_YEAR: &str = "YEAR";
pub(crate) const TIME_PART_MONTH: &str = "MONTH";
pub(crate) const TIME_PART_DAY: &str = "DAY";
pub(crate) const TIME_PART_HOUR: &str = "HOUR";
pub(crate) const TIME_PART_MINUTE: &str = "MINUTE";
pub(crate) const TIME_PART_SECOND: &str = "SECOND";
pub(crate) const TIME_PART_TIMEZONE_HOUR: &str = "TIMEZONE_HOUR";

pub fn extract(what: &str, timestamp: Time) -> Result<Box<Value>> {
    match what {
        TIME_PART_YEAR => Ok(from_int(timestamp.year() as i64)),
        TIME_PART_MONTH => Ok(from_int(timestamp.month() as i64)),
        TIME_PART_DAY => Ok(from_int(timestamp.day() as i64)),
        TIME_PART_HOUR => Ok(from_int(timestamp.hour() as i64)),
        TIME_PART_MINUTE => Ok(from_int(timestamp.minute() as i64)),
        TIME_PART_SECOND => Ok(from_int(timestamp.second() as i64)),
        TIME_PART_TIMEZONE_HOUR => {
            let zone_offset = timestamp.offset().local_minus_utc();
            Ok(from_int((zone_offset / 3600) as i64))
        }
        // the grammar has no other time word: TIMEZONE_MINUTE
        _ => {
            let zone_offset = timestamp.offset().local_minus_utc();
            Ok(from_int(((zone_offset % 3600) / 60) as i64))
        }
    }
}

// goAddDate - Go's t.AddDate(years, months, days) (normalizing overflow like Go).
fn go_add_date(timestamp: Time, years: i32, months: i32, days: i32) -> Time {
    let total = (timestamp.year() + years) as i64 * 12 + (timestamp.month0() as i64) + months as i64;
    let y = total.div_euclid(12) as i32;
    let month = total.rem_euclid(12) as u32;
    let first = chrono::NaiveDate::from_ymd_opt(y, month + 1, 1).unwrap();
    let date = first + chrono::Duration::days(timestamp.day() as i64 - 1 + days as i64);
    let naive = date.and_time(timestamp.time());
    timestamp.timezone().from_local_datetime(&naive).single().unwrap()
}

pub(crate) fn date_add(time_part: &str, qty: f64, timestamp: Time) -> Result<Box<Value>> {
    let duration: chrono::Duration;
    match time_part {
        TIME_PART_YEAR => return Ok(from_timestamp(go_add_date(timestamp, qty as i32, 0, 0))),
        TIME_PART_MONTH => return Ok(from_timestamp(go_add_date(timestamp, 0, qty as i32, 0))),
        TIME_PART_DAY => return Ok(from_timestamp(go_add_date(timestamp, 0, 0, qty as i32))),
        TIME_PART_HOUR => duration = chrono::Duration::hours(qty as i64),
        TIME_PART_MINUTE => duration = chrono::Duration::minutes(qty as i64),
        TIME_PART_SECOND => duration = chrono::Duration::seconds(qty as i64),
        _ => return Err(err_not_implemented()),
    }
    Ok(from_timestamp(timestamp + duration))
}

// dateDiff computes the difference between two times in terms of the
// `timePart` which can be years, months, days, hours, minutes or
// seconds. For difference in years, months or days, the time part,
// including timezone is ignored.
pub(crate) fn date_diff(time_part: &str, ts1: Time, ts2: Time) -> Result<Box<Value>> {
    if ts2 < ts1 {
        let mut difference = date_diff(time_part, ts2, ts1)?;
        difference.negate();
        return Ok(difference);
    }

    let duration = ts2.signed_duration_since(ts1);
    match time_part {
        TIME_PART_YEAR => Ok(from_int(whole_years_between(ts1, ts2))),
        TIME_PART_MONTH => Ok(from_int(months_since_epoch_year0(ts2) - months_since_epoch_year0(ts1))),
        TIME_PART_DAY => Ok(from_int(duration.num_days())),
        TIME_PART_HOUR => Ok(from_int(duration.num_hours())),
        TIME_PART_MINUTE => Ok(from_int(duration.num_minutes())),
        TIME_PART_SECOND => Ok(from_int(duration.num_seconds())),
        _ => Err(err_not_implemented()),
    }
}

// wholeYearsBetween - completed years from ts1 to ts2 (ts1 <= ts2), ignoring the time part.
fn whole_years_between(ts1: Time, ts2: Time) -> i64 {
    let dy = (ts2.year() - ts1.year()) as i64;
    if (ts2.month(), ts2.day()) >= (ts1.month(), ts1.day()) {
        return dy;
    }
    dy - 1
}

fn months_since_epoch_year0(timestamp: Time) -> i64 {
    12 * timestamp.year() as i64 + timestamp.month() as i64
}
