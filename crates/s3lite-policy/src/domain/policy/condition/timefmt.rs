//! time.Parse(time.RFC3339, s) and Time.Format(time.RFC3339) as the date conditions use them, with Go's error texts.

const LAYOUT: &str = "2006-01-02T15:04:05Z07:00";

/// Rfc3339Time - an instant with the UTC offset it was written in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Rfc3339Time {
    pub secs: i64,
    pub nanos: u32,
    pub offset: i32,
}

impl Rfc3339Time {
    fn key(&self) -> (i64, u32) {
        (self.secs, self.nanos)
    }
    pub fn equal(&self, other: &Rfc3339Time) -> bool {
        self.key() == other.key()
    }
    pub fn before(&self, other: &Rfc3339Time) -> bool {
        self.key() < other.key()
    }
    pub fn after(&self, other: &Rfc3339Time) -> bool {
        self.key() > other.key()
    }
}

fn is_leap(y: i64) -> bool {
    y % 4 == 0 && (y % 100 != 0 || y % 400 == 0)
}

fn days_in(month: i64, year: i64) -> i64 {
    match month {
        2 => {
            if is_leap(year) {
                29
            } else {
                28
            }
        }
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// days_from_civil - days since 1970-01-01 of a proleptic Gregorian date.
fn days_from_civil(y: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

/// civil_from_days - the inverse of days_from_civil.
fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (if month <= 2 { y + 1 } else { y }, month, day)
}

/// quote - time.quote: ASCII printable bytes as is, everything else as \xNN.
fn quote(text: &str) -> String {
    let mut out = String::from("\"");
    for byte in text.bytes() {
        if !(b' '..0x80).contains(&byte) {
            out.push_str(&format!("\\x{:02x}", byte));
        } else {
            if byte == b'"' || byte == b'\\' {
                out.push('\\');
            }
            out.push(byte as char);
        }
    }
    out.push('"');
    out
}

/// Parser - the state of the one layout walk.
struct LayoutParser<'a> {
    avalue: &'a str,
    value: &'a str,
}

fn cannot_parse(avalue: &str, elem_value: &str, layout_elem: &str) -> String {
    format!("parsing time {} as {}: cannot parse {} as {}", quote(avalue), quote(LAYOUT), quote(elem_value), quote(layout_elem))
}

fn out_of_range(avalue: &str, what: &str) -> String {
    format!("parsing time {}: {} out of range", quote(avalue), what)
}

/// getnum - time.getnum: one or two digits (two when fixed); the value and the rest.
fn getnum(text: &str, fixed: bool) -> Option<(i64, &str)> {
    let bytes = text.as_bytes();
    if bytes.is_empty() || !bytes[0].is_ascii_digit() {
        return None;
    }
    if bytes.len() < 2 || !bytes[1].is_ascii_digit() {
        if fixed {
            return None;
        }
        return Some(((bytes[0] - b'0') as i64, &text[1..]));
    }
    Some((((bytes[0] - b'0') as i64) * 10 + (bytes[1] - b'0') as i64, &text[2..]))
}

impl<'a> LayoutParser<'a> {
    fn bad(&self, hold: &str, element: &str) -> String {
        cannot_parse(self.avalue, hold, element)
    }

    /// literal - skip(value, prefix).
    fn literal(&mut self, prefix: &str) -> std::result::Result<(), String> {
        if !self.value.starts_with(prefix) {
            return Err(self.bad(self.value, prefix));
        }
        self.value = &self.value[prefix.len()..];
        Ok(())
    }

    fn num(&mut self, fixed: bool, element: &str) -> std::result::Result<i64, String> {
        let hold = self.value;
        match getnum(self.value, fixed) {
            Some((n, rest)) => {
                self.value = rest;
                Ok(n)
            }
            None => Err(self.bad(hold, element)),
        }
    }

    fn year(&mut self) -> std::result::Result<i64, String> {
        let digits = self.value.get(..4).filter(|text| text.bytes().all(|byte| byte.is_ascii_digit()));
        let (Some(digits), Some(rest)) = (digits, self.value.get(4..)) else {
            return Err(self.bad(self.value, "2006"));
        };
        self.value = rest;
        Ok(digits.bytes().fold(0, |year, digit| year * 10 + i64::from(digit - b'0')))
    }

    /// fraction - the fractional second the layout does not mention: ".ddd" or ",ddd" after the seconds.
    fn fraction(&mut self) -> std::result::Result<u32, String> {
        let bytes = self.value.as_bytes();
        let [b'.' | b',', first_digit, ..] = bytes else {
            return Ok(0);
        };
        if !first_digit.is_ascii_digit() {
            return Ok(0);
        }
        let digits = bytes[1..].iter().take_while(|byte| byte.is_ascii_digit()).count();
        // at most nine digits count; a shorter fraction is scaled up to nanoseconds
        let counted = digits.min(9);
        let mut nanos = bytes[1..=counted].iter().fold(0u64, |value, digit| value * 10 + u64::from(digit - b'0'));
        for _ in counted..9 {
            nanos *= 10;
        }
        self.value = &self.value[1 + digits..];
        Ok(nanos as u32)
    }

    /// zone - the Z07:00 element; the offset in seconds.
    fn zone(&mut self) -> std::result::Result<i32, String> {
        if self.value.starts_with('Z') {
            self.value = &self.value[1..];
            return Ok(0);
        }
        let hold = self.value;
        // a multi-byte character inside the offset is no digit: report it instead of slicing through it
        let ([sign, _, _, b':', ..], Some(hour), Some(min), Some(rest)) =
            (hold.as_bytes(), hold.get(1..3), hold.get(4..6), hold.get(6..))
        else {
            return Err(self.bad(hold, "Z07:00"));
        };
        self.value = rest;
        let hours = getnum(hour, true).map(|part| part.0);
        let minutes = hours.and_then(|_| getnum(min, true)).map(|part| part.0);
        if hours.unwrap_or(0) > 24 {
            return Err(out_of_range(self.avalue, "time zone offset hour"));
        }
        if minutes.unwrap_or(0) > 60 {
            return Err(out_of_range(self.avalue, "time zone offset minute"));
        }
        let (Some(hours), Some(minutes)) = (hours, minutes) else {
            return Err(self.bad(hold, "Z07:00"));
        };
        let offset = ((hours * 60 + minutes) * 60) as i32;
        match sign {
            b'+' => Ok(offset),
            b'-' => Ok(-offset),
            _ => Err(self.bad(hold, "Z07:00")),
        }
    }
}

impl<'a> LayoutParser<'a> {
    /// ranged - a two digit element that has to be within `lo..=hi` (reported as "<what> out of range").
    fn ranged(&mut self, element: &str, what: &str, fixed: bool, hi: i64) -> std::result::Result<i64, String> {
        let n = self.num(fixed, element)?;
        if n > hi {
            return Err(out_of_range(self.avalue, what));
        }
        Ok(n)
    }

    /// date - "2006-01-02": year, month and day (the day is validated once the whole value is read).
    fn date(&mut self) -> std::result::Result<(i64, i64, i64), String> {
        let year = self.year()?;
        self.literal("-")?;
        let month = self.num(true, "01")?;
        if !(1..=12).contains(&month) {
            return Err(out_of_range(self.avalue, "month"));
        }
        self.literal("-")?;
        let day = self.num(true, "02")?;
        Ok((year, month, day))
    }

    /// clock - "T15:04:05" with an optional fractional second: seconds since midnight and nanoseconds.
    fn clock(&mut self) -> std::result::Result<(i64, u32), String> {
        self.literal("T")?;
        let hour = self.ranged("15", "hour", false, 23)?;
        self.literal(":")?;
        let min = self.ranged("04", "minute", true, 59)?;
        self.literal(":")?;
        let sec = self.ranged("05", "second", true, 59)?;
        let nanos = self.fraction()?;
        Ok((hour * 3600 + min * 60 + sec, nanos))
    }
}

/// parse_rfc3339 - time.Parse(time.RFC3339, s) or the Go error message.
pub fn parse_rfc3339(text: &str) -> std::result::Result<Rfc3339Time, String> {
    let mut parser = LayoutParser { avalue: text, value: text };
    let (year, month, day) = parser.date()?;
    let (secs_of_day, nanos) = parser.clock()?;
    let offset = parser.zone()?;
    if !parser.value.is_empty() {
        return Err(format!("parsing time {}: extra text: {}", quote(text), quote(parser.value)));
    }
    if day < 1 || day > days_in(month, year) {
        return Err(format!("parsing time {}: day out of range", quote(text)));
    }
    let local = days_from_civil(year, month, day) * 86400 + secs_of_day;
    Ok(Rfc3339Time { secs: local - offset as i64, nanos, offset })
}

/// format_rfc3339 - Time.Format(time.RFC3339): the zone offset it was written in, no fractional seconds.
pub(crate) fn format_rfc3339(time: &Rfc3339Time) -> String {
    let local = time.secs + time.offset as i64;
    let (days, rem) = (local.div_euclid(86400), local.rem_euclid(86400));
    let (y, month, day) = civil_from_days(days);
    let mut out = format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}", y, month, day, rem / 3600, rem % 3600 / 60, rem % 60);
    if time.offset == 0 {
        out.push('Z');
    } else {
        let mins = time.offset.abs() / 60;
        out.push_str(&format!("{}{:02}:{:02}", if time.offset < 0 { '-' } else { '+' }, mins / 60, mins % 60));
    }
    out
}
