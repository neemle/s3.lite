use anyhow::anyhow;
use crate::prelude::{Error, Result};
use chrono::{NaiveDate, TimeZone};
use crate::internal::s3select::sql::timestamp_text::Part::{
    Day, Fraction, Hour, Literal, Minute, Month, Second, SecondBeforeFraction, Year, Zone,
};
use crate::internal::s3select::sql::timestamp_text::Time;
use crate::internal::s3select::sql::timestamp_text::part::Part;
use crate::internal::s3select::sql::timestamp_text::layout::Layout;
use crate::internal::s3select::sql::timestamp_text::sql_timestamp::{decimal, wire_quote};
use crate::internal::s3select::sql::timestamp_text::fields::Fields;

/// One parse of a value against a layout.
pub(super) struct TextParser<'a> {
    pub(super) layout: &'static Layout,
    pub(super) value: &'a str,
    /// the unparsed rest of `value`
    pub(super) rest: &'a str,
    pub(super) fields: Fields,
}

impl<'a> TextParser<'a> {
pub(super) fn new(layout: &'static Layout, value: &'a str) -> Self {
        let fields = Fields { year: 0, month: 1, day: 1, hour: 0, minute: 0, second: 0, nanosecond: 0, offset_seconds: 0 };
        TextParser { layout, value, rest: value, fields }
    }

pub(super) fn parse(mut self) -> Result<Time> {
        for part in self.layout.parts {
            self.read(*part)?;
        }
        if !self.rest.is_empty() {
            return Err(anyhow!("parsing time {}: extra text: {}", wire_quote(self.value), wire_quote(self.rest)));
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
    pub(super) fn digits(&mut self, min: usize, max: usize, element: &str) -> Result<u32> {
        let count = self.rest.bytes().take(max).take_while(u8::is_ascii_digit).count();
        if count < min {
            return Err(self.cannot_parse(element));
        }
        let (number, rest) = self.rest.split_at(count);
        self.rest = rest;
        Ok(decimal(number))
    }

/// `.ddd` or `,ddd` (any number of digits) when a digit follows the separator; the reference reads it even when the
/// layout has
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
            return Err(anyhow!("parsing time {}: time zone offset out of range", wire_quote(self.value)));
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

pub(super) fn out_of_range(&self, what: &str) -> Error {
        anyhow!("parsing time {}: {what} out of range", wire_quote(self.value))
    }

pub(super) fn cannot_parse(&self, element: &str) -> Error {
        self.cannot_parse_from(self.rest, element)
    }

/// `rest` is the part of the value the element could not be read from.
    fn cannot_parse_from(&self, rest: &str, element: &str) -> Error {
        anyhow!("parsing time {} as {}: cannot parse {} as {}", wire_quote(self.value), wire_quote(self.layout.text), wire_quote(rest), wire_quote(element))
    }
}
