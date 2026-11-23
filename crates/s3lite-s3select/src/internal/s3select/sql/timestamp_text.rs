//! The text form of SQL timestamps: the six layouts S3 Select accepts, parsed the way Go's `time.Parse` does, error
//! texts included (`parsing time "x" as "2006-01-02T15:04:05.999999999Z07:00": cannot parse "x" as "2006"`).
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use base64::Engine as _;

use chrono::{Datelike, NaiveDate, TimeZone, Timelike};

#[cfg(test)]
mod tests;

/// A timestamp with the zone offset it was written with.
pub(crate) type Time = chrono::DateTime<chrono::FixedOffset>;

pub(crate) const LAYOUT_YEAR: &str = "2006T";
pub(crate) const LAYOUT_MONTH: &str = "2006-01T";
pub(crate) const LAYOUT_DAY: &str = "2006-01-02T";
pub(crate) const LAYOUT_MINUTE: &str = "2006-01-02T15:04Z07:00";
pub(crate) const LAYOUT_SECOND: &str = "2006-01-02T15:04:05Z07:00";
pub(crate) const LAYOUT_NANOSECOND: &str = "2006-01-02T15:04:05.999999999Z07:00";

/// One element of a layout.
#[derive(Clone, Copy)]
enum Part {
    /// `2006`
    Year,
    /// `01`
    Month,
    /// `02`
    Day,
    /// `15`
    Hour,
    /// `04`
    Minute,
    /// `05` of a layout without fractional seconds: the value may still carry them
    Second,
    /// `05` followed by `.999999999`
    SecondBeforeFraction,
    /// `.999999999`: optional fractional seconds
    Fraction,
    /// `Z07:00`
    Zone,
    /// text that must match as it is
    Literal(&'static str),
}

/// A layout of the SQL timestamp text form: its Go layout text and its elements.
struct Layout {
    text: &'static str,
    parts: &'static [Part],
}

use Part::{Day, Fraction, Hour, Literal, Minute, Month, Second, SecondBeforeFraction, Year, Zone};

/// The layouts in the order they are tried.
static LAYOUTS: [Layout; 6] = [
    Layout { text: LAYOUT_YEAR, parts: &[Year, Literal("T")] },
    Layout { text: LAYOUT_MONTH, parts: &[Year, Literal("-"), Month, Literal("T")] },
    Layout { text: LAYOUT_DAY, parts: &[Year, Literal("-"), Month, Literal("-"), Day, Literal("T")] },
    Layout { text: LAYOUT_MINUTE, parts: &[Year, Literal("-"), Month, Literal("-"), Day, Literal("T"), Hour, Literal(":"), Minute, Zone] },
    Layout {
        text: LAYOUT_SECOND,
        parts: &[Year, Literal("-"), Month, Literal("-"), Day, Literal("T"), Hour, Literal(":"), Minute, Literal(":"), Second, Zone],
    },
    Layout {
        text: LAYOUT_NANOSECOND,
        parts: &[
            Year,
            Literal("-"),
            Month,
            Literal("-"),
            Day,
            Literal("T"),
            Hour,
            Literal(":"),
            Minute,
            Literal(":"),
            SecondBeforeFraction,
            Fraction,
            Zone,
        ],
    },
];

/// parseSQLTimestamp: the text as the first layout that fits reads it; when none fits, the error of the last layout.
pub(crate) fn parse_sql_timestamp(text: &str) -> Result<Time> {
    let mut outcome = TextParser::new(&LAYOUTS[0], text).parse();
    for layout in &LAYOUTS[1..] {
        if outcome.is_ok() {
            break;
        }
        outcome = TextParser::new(layout, text).parse();
    }
    outcome
}

/// The fields read so far; what the layout does not name has Go's default (January, the 1st, midnight, UTC).
#[derive(Clone, Copy)]
struct Fields {
    year: i32,
    month: u32,
    day: u32,
    hour: u32,
    minute: u32,
    second: u32,
    nanosecond: u32,
    offset_seconds: i32,
}

/// One parse of a value against a layout.
struct TextParser<'a> {
    layout: &'static Layout,
    value: &'a str,
    /// the unparsed rest of `value`
    rest: &'a str,
    fields: Fields,
}

impl<'a> TextParser<'a> {
    fn new(layout: &'static Layout, value: &'a str) -> Self {
        let fields = Fields { year: 0, month: 1, day: 1, hour: 0, minute: 0, second: 0, nanosecond: 0, offset_seconds: 0 };
        TextParser { layout, value, rest: value, fields }
    }

    fn parse(mut self) -> Result<Time> {
        for part in self.layout.parts {
            self.read(*part)?;
        }
        if !self.rest.is_empty() {
            return Err(anyhow!("parsing time {}: extra text: {}", go_quote(self.value), go_quote(self.rest)));
        }
        self.finish()
    }

    fn read(&mut self, part: Part) -> Result<()> {
        match part {
            Year => {
                self.fields.year = self.digits(4, 4, "2006")? as i32;
            }
            Month => self.fields.month = self.ranged_digits("01", "month", 1..=12)?,
            Day => self.fields.day = self.digits(2, 2, "02")?,
            Hour => self.fields.hour = self.ranged_digits("15", "hour", 0..=23)?,
            Minute => self.fields.minute = self.ranged_digits("04", "minute", 0..=59)?,
            Second | SecondBeforeFraction => {
                self.fields.second = self.ranged_digits("05", "second", 0..=59)?;
                if matches!(part, Second) {
                    self.read_fraction();
                }
            }
            Fraction => self.read_fraction(),
            Zone => self.read_zone()?,
            Literal(text) => {
                let Some(rest) = self.rest.strip_prefix(text) else { return Err(self.cannot_parse(text)) };
                self.rest = rest;
            }
        }
        Ok(())
    }

    /// Reads two digits that must lie in `allowed`; `element` names the layout element in the cannot-parse error and
    /// `field` the value in the out-of-range error.
    fn ranged_digits(&mut self, element: &str, field: &str, allowed: std::ops::RangeInclusive<u32>) -> Result<u32> {
        let number = self.digits(2, 2, element)?;
        if !allowed.contains(&number) {
            return Err(self.out_of_range(field));
        }
        Ok(number)
    }

    /// Reads `min..=max` digits; `element` names the layout element in the error.
    fn digits(&mut self, min: usize, max: usize, element: &str) -> Result<u32> {
        let count = self.rest.bytes().take(max).take_while(u8::is_ascii_digit).count();
        if count < min {
            return Err(self.cannot_parse(element));
        }
        let (number, rest) = self.rest.split_at(count);
        self.rest = rest;
        Ok(decimal(number))
    }

    /// `.ddd` or `,ddd` (any number of digits) when a digit follows the separator; Go reads it even when the layout has
    /// no fractional seconds.
    fn read_fraction(&mut self) {
        let bytes = self.rest.as_bytes();
        if bytes.len() < 2 || !matches!(bytes[0], b'.' | b',') || !bytes[1].is_ascii_digit() {
            return;
        }
        let count = bytes[1..].iter().take_while(|byte| byte.is_ascii_digit()).count();
        let mut nanoseconds = self.rest[1..1 + count].to_string();
        nanoseconds.truncate(9);
        while nanoseconds.len() < 9 {
            nanoseconds.push('0');
        }
        self.fields.nanosecond = decimal(&nanoseconds);
        self.rest = &self.rest[1 + count..];
    }

    /// `Z`, or `+hh:mm` / `-hh:mm`.
    fn read_zone(&mut self) -> Result<()> {
        if let Some(rest) = self.rest.strip_prefix('Z') {
            self.rest = rest;
            return Ok(());
        }
        let sign = match self.rest.as_bytes().first() {
            Some(b'+') => 1,
            Some(b'-') => -1,
            _ => return Err(self.cannot_parse("Z07:00")),
        };
        let start = self.rest;
        self.rest = &self.rest[1..];
        let hours = self.zone_digits(start)?;
        let Some(after_colon) = self.rest.strip_prefix(':') else { return Err(self.cannot_parse_from(start, "Z07:00")) };
        self.rest = after_colon;
        let minutes = self.zone_digits(start)?;
        if hours > 24 || minutes > 60 {
            return Err(anyhow!("parsing time {}: time zone offset out of range", go_quote(self.value)));
        }
        self.fields.offset_seconds = sign * (hours as i32 * 3600 + minutes as i32 * 60);
        Ok(())
    }

    /// Two digits of a zone offset; the error names the whole zone element, quoting the value from where it began.
    fn zone_digits(&mut self, zone_start: &'a str) -> Result<u32> {
        let count = self.rest.bytes().take(2).take_while(u8::is_ascii_digit).count();
        if count < 2 {
            return Err(self.cannot_parse_from(zone_start, "Z07:00"));
        }
        let (number, rest) = self.rest.split_at(2);
        self.rest = rest;
        Ok(decimal(number))
    }

    fn finish(self) -> Result<Time> {
        let fields = self.fields;
        let date = NaiveDate::from_ymd_opt(fields.year, fields.month, fields.day).ok_or_else(|| self.out_of_range("day"))?;
        let offset = chrono::FixedOffset::east_opt(fields.offset_seconds).ok_or_else(|| anyhow!("zone offset out of range"))?;
        let local = date.and_time(chrono::NaiveTime::MIN)
            + chrono::Duration::seconds(i64::from(fields.hour) * 3600 + i64::from(fields.minute) * 60 + i64::from(fields.second))
            + chrono::Duration::nanoseconds(i64::from(fields.nanosecond));
        Ok(offset.from_utc_datetime(&(local - chrono::Duration::seconds(i64::from(fields.offset_seconds)))))
    }

    fn out_of_range(&self, what: &str) -> Error {
        anyhow!("parsing time {}: {what} out of range", go_quote(self.value))
    }

    fn cannot_parse(&self, element: &str) -> Error {
        self.cannot_parse_from(self.rest, element)
    }

    /// `rest` is the part of the value the element could not be read from.
    fn cannot_parse_from(&self, rest: &str, element: &str) -> Error {
        anyhow!("parsing time {} as {}: cannot parse {} as {}", go_quote(self.value), go_quote(self.layout.text), go_quote(rest), go_quote(element))
    }
}

/// The value of a text of ASCII digits (at most nine of them).
fn decimal(digits: &str) -> u32 {
    digits.bytes().fold(0, |value, digit| value * 10 + u32::from(digit - b'0'))
}

/// Go's `time.quote`: `"` and `\` escaped with a backslash, control and non-ASCII bytes as `\xHH`.
fn go_quote(text: &str) -> String {
    let mut quoted = String::from("\"");
    for character in text.chars() {
        if (character as u32) < 0x20 || (character as u32) >= 0x80 {
            let mut buffer = [0u8; 4];
            for byte in character.encode_utf8(&mut buffer).bytes() {
                quoted.push_str(&format!("\\x{byte:02x}"));
            }
        } else {
            if character == '"' || character == '\\' {
                quoted.push('\\');
            }
            quoted.push(character);
        }
    }
    quoted.push('"');
    quoted
}

// The shortest layout that keeps every field of the timestamp that is not the default (January, the 1st, midnight, UTC).
fn shortest_layout(timestamp: &Time) -> &'static str {
    let has_zone = timestamp.offset().local_minus_utc() != 0;
    if timestamp.nanosecond() != 0 {
        LAYOUT_NANOSECOND
    } else if timestamp.second() != 0 {
        LAYOUT_SECOND
    } else if timestamp.hour() != 0 || timestamp.minute() != 0 || has_zone {
        LAYOUT_MINUTE
    } else if timestamp.day() != 1 {
        LAYOUT_DAY
    } else if timestamp.month() != 1 {
        LAYOUT_MONTH
    } else {
        LAYOUT_YEAR
    }
}

// FormatSQLTimestamp - returns the string representation of the timestamp as used in S3 Select
pub(crate) fn format_sql_timestamp(timestamp: Time) -> String {
    let layout = shortest_layout(&timestamp);
    let date = format!("{:04}-{:02}-{:02}", timestamp.year(), timestamp.month(), timestamp.day());
    let clock = format!("{:02}:{:02}", timestamp.hour(), timestamp.minute());
    let seconds = format!("{:02}", timestamp.second());
    let fraction = format!("{:09}", timestamp.nanosecond() % 1_000_000_000);
    let fraction = fraction.trim_end_matches('0');
    let fraction = if fraction.is_empty() { String::new() } else { format!(".{fraction}") };
    let zone = match timestamp.offset().local_minus_utc() {
        0 => "Z".to_string(),
        seconds_east => {
            let sign = if seconds_east < 0 { '-' } else { '+' };
            format!("{sign}{:02}:{:02}", seconds_east.abs() / 3600, (seconds_east.abs() % 3600) / 60)
        }
    };
    match layout {
        LAYOUT_YEAR => format!("{:04}T", timestamp.year()),
        LAYOUT_MONTH => format!("{:04}-{:02}T", timestamp.year(), timestamp.month()),
        LAYOUT_DAY => format!("{date}T"),
        LAYOUT_MINUTE => format!("{date}T{clock}{zone}"),
        LAYOUT_SECOND => format!("{date}T{clock}:{seconds}{zone}"),
        _ => format!("{date}T{clock}:{seconds}{fraction}{zone}"),
    }
}
