//! PORT OF go-src/internal/s3select/sql/timestampfuncs.go (180 lines)
#![warn(unused_must_use)]
use anyhow::anyhow;
use crate::internal::s3select::sql::parser::{ExtractPart, TimePart};
use crate::internal::s3select::sql::timestamp_text::Time;
use crate::internal::s3select::sql::value::{Value, from_int, from_timestamp};
use crate::prelude::Result;
use base64::Engine as _;

use chrono::{Datelike, TimeZone, Timelike};

pub(crate) fn extract(what: ExtractPart, timestamp: Time) -> Box<Value> {
    let zone_offset = timestamp.offset().local_minus_utc();
    from_int(match what {
        ExtractPart::Part(TimePart::Year) => timestamp.year() as i64,
        ExtractPart::Part(TimePart::Month) => timestamp.month() as i64,
        ExtractPart::Part(TimePart::Day) => timestamp.day() as i64,
        ExtractPart::Part(TimePart::Hour) => timestamp.hour() as i64,
        ExtractPart::Part(TimePart::Minute) => timestamp.minute() as i64,
        ExtractPart::Part(TimePart::Second) => timestamp.second() as i64,
        ExtractPart::TimezoneHour => (zone_offset / 3600) as i64,
        ExtractPart::TimezoneMinute => ((zone_offset % 3600) / 60) as i64,
    })
}

// goAddDate - Go's t.AddDate(years, months, days) (normalizing overflow like Go); None when the date is out of the
// range of the dates.
fn go_add_date(timestamp: Time, years: i32, months: i32, days: i32) -> Option<Time> {
    let total = (timestamp.year() as i64 + years as i64) * 12 + (timestamp.month0() as i64) + months as i64;
    let y = i32::try_from(total.div_euclid(12)).ok()?;
    let month = total.rem_euclid(12) as u32;
    let first = chrono::NaiveDate::from_ymd_opt(y, month + 1, 1)?;
    let date = first.checked_add_signed(chrono::Duration::days(timestamp.day() as i64 - 1 + days as i64))?;
    let naive = date.and_time(timestamp.time());
    timestamp.timezone().from_local_datetime(&naive).single()
}

pub(crate) fn date_add(time_part: TimePart, qty: f64, timestamp: Time) -> Result<Box<Value>> {
    let out_of_range = || anyhow!("DATE_ADD() result is out of the range of timestamps");
    let shifted = match time_part {
        TimePart::Year => go_add_date(timestamp, qty as i32, 0, 0),
        TimePart::Month => go_add_date(timestamp, 0, qty as i32, 0),
        TimePart::Day => go_add_date(timestamp, 0, 0, qty as i32),
        TimePart::Hour => chrono::Duration::try_hours(qty as i64).and_then(|duration| timestamp.checked_add_signed(duration)),
        TimePart::Minute => chrono::Duration::try_minutes(qty as i64).and_then(|duration| timestamp.checked_add_signed(duration)),
        TimePart::Second => chrono::Duration::try_seconds(qty as i64).and_then(|duration| timestamp.checked_add_signed(duration)),
    };
    shifted.map(from_timestamp).ok_or_else(out_of_range)
}

// dateDiff computes the difference between two times in terms of the
// `timePart` which can be years, months, days, hours, minutes or
// seconds. For difference in years, months or days, the time part,
// including timezone is ignored.
pub(crate) fn date_diff(time_part: TimePart, ts1: Time, ts2: Time) -> Box<Value> {
    if ts2 < ts1 {
        let mut difference = date_diff(time_part, ts2, ts1);
        difference.negate();
        return difference;
    }

    let duration = ts2.signed_duration_since(ts1);
    from_int(match time_part {
        TimePart::Year => whole_years_between(ts1, ts2),
        TimePart::Month => months_since_epoch_year0(ts2) - months_since_epoch_year0(ts1),
        TimePart::Day => duration.num_days(),
        TimePart::Hour => duration.num_hours(),
        TimePart::Minute => duration.num_minutes(),
        TimePart::Second => duration.num_seconds(),
    })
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
