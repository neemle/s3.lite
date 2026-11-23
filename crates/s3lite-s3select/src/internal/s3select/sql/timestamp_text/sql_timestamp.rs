use anyhow::anyhow;
use crate::prelude::{Error, Result};
use chrono::{Datelike, NaiveDate, TimeZone, Timelike};
use crate::internal::s3select::sql::timestamp_text::Part::{
    Day, Fraction, Hour, Literal, Minute, Month, Second, SecondBeforeFraction, Year, Zone,
};
use crate::internal::s3select::sql::timestamp_text::time::Time;
use crate::internal::s3select::sql::timestamp_text::constants::{LAYOUTS, LAYOUT_DAY, LAYOUT_MINUTE, LAYOUT_MONTH, LAYOUT_NANOSECOND, LAYOUT_SECOND, LAYOUT_YEAR};
use crate::internal::s3select::sql::timestamp_text::text_parser::TextParser;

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

/// The value of a text of ASCII digits (at most nine of them).
pub(super) fn decimal(digits: &str) -> u32 {
    digits.bytes().fold(0, |value, digit| value * 10 + u32::from(digit - b'0'))
}

/// Go's `time.quote`: `"` and `\` escaped with a backslash, control and non-ASCII bytes as `\xHH`.
pub(super) fn go_quote(text: &str) -> String {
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
