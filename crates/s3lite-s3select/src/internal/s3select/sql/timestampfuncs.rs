//! PORT OF go-src/internal/s3select/sql/timestampfuncs.go (180 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use chrono::{Datelike, TimeZone, Timelike};

// Go time.Time (with zone offset) -> chrono DateTime<FixedOffset>
pub type Time = chrono::DateTime<chrono::FixedOffset>;

pub(crate) const layoutYear: &str = "2006T";
pub(crate) const layoutMonth: &str = "2006-01T";
pub(crate) const layoutDay: &str = "2006-01-02T";
pub(crate) const layoutMinute: &str = "2006-01-02T15:04Z07:00";
pub(crate) const layoutSecond: &str = "2006-01-02T15:04:05Z07:00";
pub(crate) const layoutNanosecond: &str = "2006-01-02T15:04:05.999999999Z07:00";

pub(crate) static tformats: &[&str] = &[
    layoutYear,
    layoutMonth,
    layoutDay,
    layoutMinute,
    layoutSecond,
    layoutNanosecond,
];

// layoutParts says which components a layout of tformats has.
#[derive(Clone, Copy)]
struct layoutParts {
    hasMonth: bool,
    hasDay: bool,
    hasTime: bool,
    hasSec: bool,
}

fn layoutPartsOf(layout: &str) -> layoutParts {
    let (hasMonth, hasDay, hasTime, hasSec) = match layout {
        layoutYear => (false, false, false, false),
        layoutMonth => (true, false, false, false),
        layoutDay => (true, true, false, false),
        layoutMinute => (true, true, true, false),
        _ => (true, true, true, true),
    };
    layoutParts { hasMonth, hasDay, hasTime, hasSec }
}

fn layoutPattern(p: layoutParts) -> String {
    let mut pat = String::from(r"^(\d{4})");
    if p.hasMonth {
        pat.push_str(r"-(\d{2})");
    }
    if p.hasDay {
        pat.push_str(r"-(\d{2})");
    }
    pat.push('T');
    if p.hasTime {
        pat.push_str(r"(\d{2}):(\d{2})");
        if p.hasSec {
            pat.push_str(r":(\d{2})");
            // Go accepts fractional seconds even if the layout has none.
            pat.push_str(r"(?:[.,](\d{1,9}))?");
        }
        pat.push_str(r"(Z|[+-]\d{2}:\d{2})");
    }
    pat.push('$');
    pat
}

// parsedTime holds the components captured by layoutPattern (a missing component has Go's default).
struct parsedTime {
    year: i32,
    month: u32,
    day: u32,
    hour: u32,
    min: u32,
    sec: u32,
    nsec: u32,
    offset: i32,
}

type captureGroups<'t> = dyn Iterator<Item = Option<regex::Match<'t>>> + 't;

// nextNum parses the next capture group as a number.
fn nextNum<T>(groups: &mut captureGroups<'_>) -> Result<T>
where
    T: std::str::FromStr,
    T::Err: std::error::Error + Send + Sync + 'static,
{
    Ok(groups.next().flatten().unwrap().as_str().parse()?)
}

// parseFraction converts the fractional seconds digits to nanoseconds.
fn parseFraction(digits: &str) -> Result<u32> {
    let mut fs = digits.to_string();
    while fs.len() < 9 {
        fs.push('0');
    }
    Ok(fs.parse()?)
}

// parseZoneOffset converts `Z` or `+hh:mm` / `-hh:mm` to seconds east of UTC.
fn parseZoneOffset(z: &str) -> Result<i32> {
    if z == "Z" {
        return Ok(0);
    }
    let sign = if z.starts_with('-') { -1 } else { 1 };
    let hh: i32 = z[1..3].parse()?;
    let mm: i32 = z[4..6].parse()?;
    Ok(sign * (hh * 3600 + mm * 60))
}

// parseClock reads the time of day (and zone) groups into `t`.
fn parseClock(hasSec: bool, groups: &mut captureGroups<'_>, t: &mut parsedTime) -> Result<()> {
    t.hour = nextNum(groups)?;
    t.min = nextNum(groups)?;
    if hasSec {
        t.sec = nextNum(groups)?;
        if let Some(f) = groups.next().flatten() {
            t.nsec = parseFraction(f.as_str())?;
        }
    }
    t.offset = parseZoneOffset(groups.next().flatten().unwrap().as_str())?;
    Ok(())
}

fn parseCaptures(p: layoutParts, caps: &regex::Captures<'_>) -> Result<parsedTime> {
    let mut groups = caps.iter().skip(1);
    let mut t = parsedTime { year: 0, month: 1, day: 1, hour: 0, min: 0, sec: 0, nsec: 0, offset: 0 };
    t.year = nextNum(&mut groups)?;
    if p.hasMonth {
        t.month = nextNum(&mut groups)?;
    }
    if p.hasDay {
        t.day = nextNum(&mut groups)?;
    }
    if p.hasTime {
        parseClock(p.hasSec, &mut groups, &mut t)?;
    }
    Ok(t)
}

fn timeFromParsed(t: &parsedTime, s: &str) -> Result<Time> {
    let tz = chrono::FixedOffset::east_opt(t.offset).ok_or_else(|| anyhow!("zone offset out of range"))?;
    let nd = chrono::NaiveDate::from_ymd_opt(t.year, t.month, t.day)
        .ok_or_else(|| anyhow!("parsing time \"{s}\": day out of range"))?;
    let nt = chrono::NaiveTime::from_hms_nano_opt(t.hour, t.min, t.sec, t.nsec)
        .ok_or_else(|| anyhow!("parsing time \"{s}\": hour out of range"))?;
    match tz.from_local_datetime(&nd.and_time(nt)).single() {
        Some(t) => Ok(t),
        None => Err(anyhow!("parsing time \"{s}\": invalid")),
    }
}

// goTimeParse - minimal emulation of Go's time.Parse(layout, s) for the layouts above.
fn goTimeParse(layout: &str, s: &str) -> Result<Time> {
    // TODO(port): hand-rolled emulation of time.Parse for the six layouts in tformats.
    let parts = layoutPartsOf(layout);
    let re = regex::Regex::new(&layoutPattern(parts)).unwrap();
    let Some(caps) = re.captures(s) else {
        return Err(match crate::vendor::time::Parse(layout, s) {
            Err(e) => e,
            Ok(_) => anyhow!("parsing time \"{s}\" as \"{layout}\": cannot parse"),
        })
    };
    timeFromParsed(&parseCaptures(parts, &caps)?, s)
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
            let frac = if frac.is_empty() { String::new() } else { format!(".{frac}") };
            format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}{}{}", t.year(), t.month(), t.day(), t.hour(), t.minute(), t.second(), frac, zone(t))
        }
    }
}

pub(crate) fn parseSQLTimestamp(s: &str) -> Result<Time> {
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
pub(crate) fn FormatSQLTimestamp(t: Time) -> String {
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

pub(crate) const timePartYear: &str = "YEAR";
pub(crate) const timePartMonth: &str = "MONTH";
pub(crate) const timePartDay: &str = "DAY";
pub(crate) const timePartHour: &str = "HOUR";
pub(crate) const timePartMinute: &str = "MINUTE";
pub(crate) const timePartSecond: &str = "SECOND";
pub(crate) const timePartTimezoneHour: &str = "TIMEZONE_HOUR";
pub(crate) const timePartTimezoneMinute: &str = "TIMEZONE_MINUTE";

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

pub(crate) fn dateAdd(timePart: &str, qty: f64, t: Time) -> Result<Box<Value>> {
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
pub(crate) fn dateDiff(timePart: &str, ts1: Time, ts2: Time) -> Result<Box<Value>> {
    if ts2 < ts1 {
        let mut v = dateDiff(timePart, ts2, ts1)?;
        v.negate();
        return Ok(v);
    }

    let duration = ts2.signed_duration_since(ts1);
    match timePart {
        timePartYear => Ok(FromInt(wholeYearsBetween(ts1, ts2))),
        timePartMonth => Ok(FromInt(monthsSinceEpochYear0(ts2) - monthsSinceEpochYear0(ts1))),
        timePartDay => Ok(FromInt(duration.num_days())),
        timePartHour => Ok(FromInt(duration.num_hours())),
        timePartMinute => Ok(FromInt(duration.num_minutes())),
        timePartSecond => Ok(FromInt(duration.num_seconds())),
        _ => Err(errNotImplemented()),
    }
}

// wholeYearsBetween - completed years from ts1 to ts2 (ts1 <= ts2), ignoring the time part.
fn wholeYearsBetween(ts1: Time, ts2: Time) -> i64 {
    let dy = (ts2.year() - ts1.year()) as i64;
    if (ts2.month(), ts2.day()) >= (ts1.month(), ts1.day()) {
        return dy;
    }
    dy - 1
}

fn monthsSinceEpochYear0(t: Time) -> i64 {
    12 * t.year() as i64 + t.month() as i64
}
