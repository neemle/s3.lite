//! PORT OF go-src/internal/s3select/sql/timestampfuncs.go (180 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use chrono::{Datelike, TimeZone, Timelike};

// Go time.Time (with zone offset) -> chrono DateTime<FixedOffset>
pub type Time = chrono::DateTime<chrono::FixedOffset>;

pub(crate) const LAYOUT_YEAR: &str = "2006T";
pub(crate) const LAYOUT_MONTH: &str = "2006-01T";
pub(crate) const LAYOUT_DAY: &str = "2006-01-02T";
pub(crate) const LAYOUT_MINUTE: &str = "2006-01-02T15:04Z07:00";
pub(crate) const LAYOUT_SECOND: &str = "2006-01-02T15:04:05Z07:00";
pub(crate) const LAYOUT_NANOSECOND: &str = "2006-01-02T15:04:05.999999999Z07:00";

pub(crate) static TFORMATS: &[&str] = &[
    LAYOUT_YEAR,
    LAYOUT_MONTH,
    LAYOUT_DAY,
    LAYOUT_MINUTE,
    LAYOUT_SECOND,
    LAYOUT_NANOSECOND,
];

// layoutParts says which components a layout of tformats has.
#[derive(Clone, Copy)]
struct LayoutParts {
    has_month: bool,
    has_day: bool,
    has_time: bool,
    has_sec: bool,
}

fn layout_parts_of(layout: &str) -> LayoutParts {
    let (has_month, has_day, has_time, has_sec) = match layout {
        LAYOUT_YEAR => (false, false, false, false),
        LAYOUT_MONTH => (true, false, false, false),
        LAYOUT_DAY => (true, true, false, false),
        LAYOUT_MINUTE => (true, true, true, false),
        _ => (true, true, true, true),
    };
    LayoutParts { has_month, has_day, has_time, has_sec }
}

fn layout_pattern(parts: LayoutParts) -> String {
    let mut pat = String::from(r"^(\d{4})");
    if parts.has_month {
        pat.push_str(r"-(\d{2})");
    }
    if parts.has_day {
        pat.push_str(r"-(\d{2})");
    }
    pat.push('T');
    if parts.has_time {
        pat.push_str(r"(\d{2}):(\d{2})");
        if parts.has_sec {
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
struct ParsedTime {
    year: i32,
    month: u32,
    day: u32,
    hour: u32,
    min: u32,
    sec: u32,
    nsec: u32,
    offset: i32,
}

type CaptureGroups<'t> = dyn Iterator<Item = Option<regex::Match<'t>>> + 't;

// nextNum parses the next capture group as a number.
fn next_num<T>(groups: &mut CaptureGroups<'_>) -> Result<T>
where
    T: std::str::FromStr,
    T::Err: std::error::Error + Send + Sync + 'static,
{
    Ok(groups.next().flatten().unwrap().as_str().parse()?)
}

// parseFraction converts the fractional seconds digits to nanoseconds.
fn parse_fraction(digits: &str) -> Result<u32> {
    let mut fs = digits.to_string();
    while fs.len() < 9 {
        fs.push('0');
    }
    Ok(fs.parse()?)
}

// parseZoneOffset converts `Z` or `+hh:mm` / `-hh:mm` to seconds east of UTC.
fn parse_zone_offset(z: &str) -> Result<i32> {
    if z == "Z" {
        return Ok(0);
    }
    let sign = if z.starts_with('-') { -1 } else { 1 };
    let hh: i32 = z[1..3].parse()?;
    let mm: i32 = z[4..6].parse()?;
    Ok(sign * (hh * 3600 + mm * 60))
}

// parseClock reads the time of day (and zone) groups into `t`.
fn parse_clock(has_sec: bool, groups: &mut CaptureGroups<'_>, parsed_time: &mut ParsedTime) -> Result<()> {
    parsed_time.hour = next_num(groups)?;
    parsed_time.min = next_num(groups)?;
    if has_sec {
        parsed_time.sec = next_num(groups)?;
        if let Some(f) = groups.next().flatten() {
            parsed_time.nsec = parse_fraction(f.as_str())?;
        }
    }
    parsed_time.offset = parse_zone_offset(groups.next().flatten().unwrap().as_str())?;
    Ok(())
}

fn parse_captures(parts: LayoutParts, caps: &regex::Captures<'_>) -> Result<ParsedTime> {
    let mut groups = caps.iter().skip(1);
    let mut parsed = ParsedTime { year: 0, month: 1, day: 1, hour: 0, min: 0, sec: 0, nsec: 0, offset: 0 };
    parsed.year = next_num(&mut groups)?;
    if parts.has_month {
        parsed.month = next_num(&mut groups)?;
    }
    if parts.has_day {
        parsed.day = next_num(&mut groups)?;
    }
    if parts.has_time {
        parse_clock(parts.has_sec, &mut groups, &mut parsed)?;
    }
    Ok(parsed)
}

fn time_from_parsed(parsed: &ParsedTime, text: &str) -> Result<Time> {
    let tz = chrono::FixedOffset::east_opt(parsed.offset).ok_or_else(|| anyhow!("zone offset out of range"))?;
    let nd = chrono::NaiveDate::from_ymd_opt(parsed.year, parsed.month, parsed.day)
        .ok_or_else(|| anyhow!("parsing time \"{text}\": day out of range"))?;
    let nt = chrono::NaiveTime::from_hms_nano_opt(parsed.hour, parsed.min, parsed.sec, parsed.nsec)
        .ok_or_else(|| anyhow!("parsing time \"{text}\": hour out of range"))?;
    match tz.from_local_datetime(&nd.and_time(nt)).single() {
        Some(time) => Ok(time),
        None => Err(anyhow!("parsing time \"{text}\": invalid")),
    }
}

// goTimeParse - minimal emulation of Go's time.Parse(layout, s) for the layouts above.
fn go_time_parse(layout: &str, text: &str) -> Result<Time> {
    // TODO(port): hand-rolled emulation of time.Parse for the six layouts in tformats.
    let parts = layout_parts_of(layout);
    let re = regex::Regex::new(&layout_pattern(parts)).unwrap();
    let Some(caps) = re.captures(text) else {
        return Err(match crate::vendor::time::parse_text(layout, text) {
            Err(error) => error,
            Ok(_) => anyhow!("parsing time \"{text}\" as \"{layout}\": cannot parse"),
        })
    };
    time_from_parsed(&parse_captures(parts, &caps)?, text)
}

// goTimeFormat - minimal emulation of Go's t.Format(layout) for the layouts above.
fn go_time_format(timestamp: &Time, layout: &str) -> String {
    let zone = |timestamp: &Time| -> String {
        let off = timestamp.offset().local_minus_utc();
        if off == 0 {
            "Z".to_string()
        } else {
            let sign = if off < 0 { '-' } else { '+' };
            let magnitude = off.abs();
            format!("{}{:02}:{:02}", sign, magnitude / 3600, (magnitude % 3600) / 60)
        }
    };
    match layout {
        LAYOUT_YEAR => format!("{:04}T", timestamp.year()),
        LAYOUT_MONTH => format!("{:04}-{:02}T", timestamp.year(), timestamp.month()),
        LAYOUT_DAY => format!("{:04}-{:02}-{:02}T", timestamp.year(), timestamp.month(), timestamp.day()),
        LAYOUT_MINUTE => format!("{:04}-{:02}-{:02}T{:02}:{:02}{}", timestamp.year(), timestamp.month(), timestamp.day(), timestamp.hour(), timestamp.minute(), zone(timestamp)),
        LAYOUT_SECOND => format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}{}", timestamp.year(), timestamp.month(), timestamp.day(), timestamp.hour(), timestamp.minute(), timestamp.second(), zone(timestamp)),
        _ => {
            let frac = format!("{:09}", timestamp.nanosecond() % 1_000_000_000);
            let frac = frac.trim_end_matches('0');
            let frac = if frac.is_empty() { String::new() } else { format!(".{frac}") };
            format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}{}{}", timestamp.year(), timestamp.month(), timestamp.day(), timestamp.hour(), timestamp.minute(), timestamp.second(), frac, zone(timestamp))
        }
    }
}

pub(crate) fn parse_sql_timestamp(text: &str) -> Result<Time> {
    let mut last: Option<Error> = None;
    for f in TFORMATS.iter() {
        match go_time_parse(f, text) {
            Ok(token) => return Ok(token),
            Err(error) => last = Some(error),
        }
    }
    Err(last.unwrap())
}

// FormatSQLTimestamp - returns the a string representation of the
// timestamp as used in S3 Select
pub(crate) fn format_sql_timestamp(timestamp: Time) -> String {
    let zone_offset = timestamp.offset().local_minus_utc();
    let has_zone = zone_offset != 0;
    let has_frac_second = timestamp.nanosecond() != 0;
    let has_second = timestamp.second() != 0;
    let has_time = timestamp.hour() != 0 || timestamp.minute() != 0;
    let has_day = timestamp.day() != 1;
    let has_month = timestamp.month() != 1;

    if has_frac_second {
        go_time_format(&timestamp, LAYOUT_NANOSECOND)
    } else if has_second {
        go_time_format(&timestamp, LAYOUT_SECOND)
    } else if has_time || has_zone {
        go_time_format(&timestamp, LAYOUT_MINUTE)
    } else if has_day {
        go_time_format(&timestamp, LAYOUT_DAY)
    } else if has_month {
        go_time_format(&timestamp, LAYOUT_MONTH)
    } else {
        go_time_format(&timestamp, LAYOUT_YEAR)
    }
}

pub(crate) const TIME_PART_YEAR: &str = "YEAR";
pub(crate) const TIME_PART_MONTH: &str = "MONTH";
pub(crate) const TIME_PART_DAY: &str = "DAY";
pub(crate) const TIME_PART_HOUR: &str = "HOUR";
pub(crate) const TIME_PART_MINUTE: &str = "MINUTE";
pub(crate) const TIME_PART_SECOND: &str = "SECOND";
pub(crate) const TIME_PART_TIMEZONE_HOUR: &str = "TIMEZONE_HOUR";
pub(crate) const TIME_PART_TIMEZONE_MINUTE: &str = "TIMEZONE_MINUTE";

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
        TIME_PART_TIMEZONE_MINUTE => {
            let zone_offset = timestamp.offset().local_minus_utc();
            Ok(from_int(((zone_offset % 3600) / 60) as i64))
        }
        _ => {
            // This does not happen
            Err(err_not_implemented())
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
