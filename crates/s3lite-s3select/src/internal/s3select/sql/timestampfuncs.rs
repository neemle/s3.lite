//! PORT OF go-src/internal/s3select/sql/timestampfuncs.go (180 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use chrono::{Datelike, TimeZone, Timelike};

// Go time.Time (with zone offset) -> chrono DateTime<FixedOffset>
pub type Time = chrono::DateTime<chrono::FixedOffset>;

pub const layoutYear: &str = "2006T";
pub const layoutMonth: &str = "2006-01T";
pub const layoutDay: &str = "2006-01-02T";
pub const layoutMinute: &str = "2006-01-02T15:04Z07:00";
pub const layoutSecond: &str = "2006-01-02T15:04:05Z07:00";
pub const layoutNanosecond: &str = "2006-01-02T15:04:05.999999999Z07:00";

pub static tformats: &[&str] = &[
    layoutYear,
    layoutMonth,
    layoutDay,
    layoutMinute,
    layoutSecond,
    layoutNanosecond,
];

// goTimeParse - minimal emulation of Go's time.Parse(layout, s) for the layouts above.
fn goTimeParse(layout: &str, s: &str) -> Result<Time> {
    // TODO(port): hand-rolled emulation of time.Parse for the six layouts in tformats.
    let (hasMonth, hasDay, hasTime, hasSec, hasFrac) = match layout {
        layoutYear => (false, false, false, false, false),
        layoutMonth => (true, false, false, false, false),
        layoutDay => (true, true, false, false, false),
        layoutMinute => (true, true, true, false, false),
        layoutSecond => (true, true, true, true, false),
        _ => (true, true, true, true, true),
    };
    let mut pat = String::from(r"^(\d{4})");
    if hasMonth {
        pat.push_str(r"-(\d{2})");
    }
    if hasDay {
        pat.push_str(r"-(\d{2})");
    }
    pat.push('T');
    if hasTime {
        pat.push_str(r"(\d{2}):(\d{2})");
        if hasSec {
            pat.push_str(r":(\d{2})");
            // Go accepts fractional seconds even if the layout has none.
            pat.push_str(r"(?:[.,](\d{1,9}))?");
        }
        pat.push_str(r"(Z|[+-]\d{2}:\d{2})");
    }
    pat.push('$');
    let re = regex::Regex::new(&pat).unwrap();
    let caps = match re.captures(s) {
        Some(c) => c,
        // the exact text of Go's time.ParseError (which element failed, quoting) comes from the faithful time parser
        None => {
            return Err(match crate::vendor::time::Parse(layout, s) {
                Err(e) => e,
                Ok(_) => anyhow!("parsing time \"{}\" as \"{}\": cannot parse", s, layout),
            })
        }
    };
    let mut idx = 1;
    let year: i32 = caps[idx].parse()?;
    idx += 1;
    let mut month = 1u32;
    let mut day = 1u32;
    let (mut hour, mut min, mut sec, mut nsec) = (0u32, 0u32, 0u32, 0u32);
    let mut offset = 0i32;
    if hasMonth {
        month = caps[idx].parse()?;
        idx += 1;
    }
    if hasDay {
        day = caps[idx].parse()?;
        idx += 1;
    }
    if hasTime {
        hour = caps[idx].parse()?;
        idx += 1;
        min = caps[idx].parse()?;
        idx += 1;
        if hasSec {
            sec = caps[idx].parse()?;
            idx += 1;
            if let Some(f) = caps.get(idx) {
                let mut fs = f.as_str().to_string();
                while fs.len() < 9 {
                    fs.push('0');
                }
                nsec = fs.parse()?;
            }
            idx += 1;
        }
        let z = &caps[idx];
        if z != "Z" {
            let sign = if z.starts_with('-') { -1 } else { 1 };
            let hh: i32 = z[1..3].parse()?;
            let mm: i32 = z[4..6].parse()?;
            offset = sign * (hh * 3600 + mm * 60);
        }
    }
    let tz = chrono::FixedOffset::east_opt(offset).ok_or_else(|| anyhow!("zone offset out of range"))?;
    let nd = chrono::NaiveDate::from_ymd_opt(year, month, day).ok_or_else(|| anyhow!("parsing time \"{}\": day out of range", s))?;
    let nt = chrono::NaiveTime::from_hms_nano_opt(hour, min, sec, nsec).ok_or_else(|| anyhow!("parsing time \"{}\": hour out of range", s))?;
    match tz.from_local_datetime(&nd.and_time(nt)).single() {
        Some(t) => Ok(t),
        None => Err(anyhow!("parsing time \"{}\": invalid", s)),
    }
}

// goTimeFormat - minimal emulation of Go's t.Format(layout) for the layouts above.
fn goTimeFormat(t: &Time, layout: &str) -> String {
    let zone = |t: &Time| -> String {
        let off = t.offset().local_minus_utc();
        if off == 0 {
            "Z".to_string()
        } else {
            let sign = if off < 0 { '-' } else { '+' };
            let a = off.abs();
            format!("{}{:02}:{:02}", sign, a / 3600, (a % 3600) / 60)
        }
    };
    match layout {
        layoutYear => format!("{:04}T", t.year()),
        layoutMonth => format!("{:04}-{:02}T", t.year(), t.month()),
        layoutDay => format!("{:04}-{:02}-{:02}T", t.year(), t.month(), t.day()),
        layoutMinute => format!("{:04}-{:02}-{:02}T{:02}:{:02}{}", t.year(), t.month(), t.day(), t.hour(), t.minute(), zone(t)),
        layoutSecond => format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}{}", t.year(), t.month(), t.day(), t.hour(), t.minute(), t.second(), zone(t)),
        _ => {
            let frac = format!("{:09}", t.nanosecond() % 1_000_000_000);
            let frac = frac.trim_end_matches('0');
            let frac = if frac.is_empty() { String::new() } else { format!(".{}", frac) };
            format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}{}{}", t.year(), t.month(), t.day(), t.hour(), t.minute(), t.second(), frac, zone(t))
        }
    }
}

pub fn parseSQLTimestamp(s: &str) -> Result<Time> {
    let mut last: Option<Error> = None;
    for f in tformats.iter() {
        match goTimeParse(f, s) {
            Ok(t) => return Ok(t),
            Err(e) => last = Some(e),
        }
    }
    Err(last.unwrap())
}

// FormatSQLTimestamp - returns the a string representation of the
// timestamp as used in S3 Select
pub fn FormatSQLTimestamp(t: Time) -> String {
    let zoneOffset = t.offset().local_minus_utc();
    let hasZone = zoneOffset != 0;
    let hasFracSecond = t.nanosecond() != 0;
    let hasSecond = t.second() != 0;
    let hasTime = t.hour() != 0 || t.minute() != 0;
    let hasDay = t.day() != 1;
    let hasMonth = t.month() != 1;

    if hasFracSecond {
        goTimeFormat(&t, layoutNanosecond)
    } else if hasSecond {
        goTimeFormat(&t, layoutSecond)
    } else if hasTime || hasZone {
        goTimeFormat(&t, layoutMinute)
    } else if hasDay {
        goTimeFormat(&t, layoutDay)
    } else if hasMonth {
        goTimeFormat(&t, layoutMonth)
    } else {
        goTimeFormat(&t, layoutYear)
    }
}

pub const timePartYear: &str = "YEAR";
pub const timePartMonth: &str = "MONTH";
pub const timePartDay: &str = "DAY";
pub const timePartHour: &str = "HOUR";
pub const timePartMinute: &str = "MINUTE";
pub const timePartSecond: &str = "SECOND";
pub const timePartTimezoneHour: &str = "TIMEZONE_HOUR";
pub const timePartTimezoneMinute: &str = "TIMEZONE_MINUTE";

pub fn extract(what: &str, t: Time) -> Result<Box<Value>> {
    match what {
        timePartYear => Ok(FromInt(t.year() as i64)),
        timePartMonth => Ok(FromInt(t.month() as i64)),
        timePartDay => Ok(FromInt(t.day() as i64)),
        timePartHour => Ok(FromInt(t.hour() as i64)),
        timePartMinute => Ok(FromInt(t.minute() as i64)),
        timePartSecond => Ok(FromInt(t.second() as i64)),
        timePartTimezoneHour => {
            let zoneOffset = t.offset().local_minus_utc();
            Ok(FromInt((zoneOffset / 3600) as i64))
        }
        timePartTimezoneMinute => {
            let zoneOffset = t.offset().local_minus_utc();
            Ok(FromInt(((zoneOffset % 3600) / 60) as i64))
        }
        _ => {
            // This does not happen
            Err(errNotImplemented())
        }
    }
}

// goAddDate - Go's t.AddDate(years, months, days) (normalizing overflow like Go).
fn goAddDate(t: Time, years: i32, months: i32, days: i32) -> Time {
    let total = (t.year() + years) as i64 * 12 + (t.month0() as i64) + months as i64;
    let y = total.div_euclid(12) as i32;
    let m = total.rem_euclid(12) as u32;
    let first = chrono::NaiveDate::from_ymd_opt(y, m + 1, 1).unwrap();
    let date = first + chrono::Duration::days(t.day() as i64 - 1 + days as i64);
    let naive = date.and_time(t.time());
    t.timezone().from_local_datetime(&naive).single().unwrap()
}

pub fn dateAdd(timePart: &str, qty: f64, t: Time) -> Result<Box<Value>> {
    let duration: chrono::Duration;
    match timePart {
        timePartYear => return Ok(FromTimestamp(goAddDate(t, qty as i32, 0, 0))),
        timePartMonth => return Ok(FromTimestamp(goAddDate(t, 0, qty as i32, 0))),
        timePartDay => return Ok(FromTimestamp(goAddDate(t, 0, 0, qty as i32))),
        timePartHour => duration = chrono::Duration::hours(qty as i64),
        timePartMinute => duration = chrono::Duration::minutes(qty as i64),
        timePartSecond => duration = chrono::Duration::seconds(qty as i64),
        _ => return Err(errNotImplemented()),
    }
    Ok(FromTimestamp(t + duration))
}

// dateDiff computes the difference between two times in terms of the
// `timePart` which can be years, months, days, hours, minutes or
// seconds. For difference in years, months or days, the time part,
// including timezone is ignored.
pub fn dateDiff(timePart: &str, ts1: Time, ts2: Time) -> Result<Box<Value>> {
    if ts2 < ts1 {
        let mut v = dateDiff(timePart, ts2, ts1)?;
        v.negate();
        return Ok(v);
    }

    let duration = ts2.signed_duration_since(ts1);
    let (y1, mut m1, d1) = (ts1.year(), ts1.month() as i64, ts1.day());
    let (y2, mut m2, d2) = (ts2.year(), ts2.month() as i64, ts2.day());

    match timePart {
        timePartYear => {
            let dy = (y2 - y1) as i64;
            if m2 > m1 || (m2 == m1 && d2 >= d1) {
                return Ok(FromInt(dy));
            }
            return Ok(FromInt(dy - 1));
        }
        timePartMonth => {
            m1 += 12 * y1 as i64;
            m2 += 12 * y2 as i64;

            return Ok(FromInt(m2 - m1));
        }
        timePartDay => return Ok(FromInt(duration.num_days())),
        timePartHour => {
            let hours = duration.num_hours();
            return Ok(FromInt(hours));
        }
        timePartMinute => {
            let minutes = duration.num_minutes();
            return Ok(FromInt(minutes));
        }
        timePartSecond => {
            let seconds = duration.num_seconds();
            return Ok(FromInt(seconds));
        }
        _ => {}
    }
    Err(errNotImplemented())
}
