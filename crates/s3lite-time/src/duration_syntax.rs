//! Exact port of Go's `time.ParseDuration` (and of the identical parser pkg/xtime falls back to with the extra
//! `d` and `w` units), including the overflow rules and the error texts.

/// Largest magnitude accepted while accumulating: std `time.ParseDuration` works on uint64 and allows 1<<63 (so that
/// "-9223372036854775808ns" parses), the xtime copy works on int64 and stops at 1<<63-1.
pub const LIMIT_STD: u64 = 1 << 63;
pub const LIMIT_INT64: u64 = (1 << 63) - 1;

/// (unit name, nanoseconds) of the std units.
const STD_UNITS: &[(&str, u64)] = &[
    ("ns", 1),
    ("us", 1_000),
    ("\u{00b5}s", 1_000), // U+00B5 = micro symbol
    ("\u{03bc}s", 1_000), // U+03BC = Greek letter mu
    ("ms", 1_000_000),
    ("s", 1_000_000_000),
    ("m", 60 * 1_000_000_000),
    ("h", 3600 * 1_000_000_000),
];
const DAY_NS: u64 = 24 * 3600 * 1_000_000_000;

fn unit_of(unit: &str, extended: bool) -> Option<u64> {
    if let Some((_, scale)) = STD_UNITS.iter().find(|(n, _)| *n == unit) {
        return Some(*scale);
    }
    if extended {
        match unit {
            "d" => return Some(DAY_NS),
            "w" => return Some(7 * DAY_NS),
            _ => {}
        }
    }
    None
}

// leadingInt consumes the leading [0-9]* from s. None = overflow.
fn leading_int(bytes: &[u8], limit: u64) -> Option<(u64, usize)> {
    let mut x: u64 = 0;
    let mut i = 0;
    while i < bytes.len() {
        let byte = bytes[i];
        if !byte.is_ascii_digit() {
            break;
        }
        if x > limit / 10 {
            return None;
        }
        x = x * 10 + (byte - b'0') as u64;
        if x > limit {
            return None;
        }
        i += 1;
    }
    Some((x, i))
}

// leadingFraction consumes the leading [0-9]* from s; it just stops accumulating precision on overflow.
fn leading_fraction(bytes: &[u8], limit: u64) -> (u64, f64, usize) {
    let mut x: u64 = 0;
    let mut scale: f64 = 1.0;
    let mut overflow = false;
    let mut i = 0;
    while i < bytes.len() {
        let byte = bytes[i];
        if !byte.is_ascii_digit() {
            break;
        }
        i += 1;
        if overflow {
            continue;
        }
        if x > ((1u64 << 63) - 1) / 10 {
            overflow = true;
            continue;
        }
        let y = x * 10 + (byte - b'0') as u64;
        if y > limit {
            overflow = true;
            continue;
        }
        x = y;
        scale *= 10.0;
    }
    (x, scale, i)
}

/// The integer and fraction digits of one `[0-9]*(\.[0-9]*)?` number of a duration string.
struct DurationNumber {
    int: u64,
    frac: u64,
    scale: f64,
}

/// Context of one `parse_duration_wire` call: the original text and the error flavour.
struct DurationParser<'a> {
    orig: &'a str,
    limit: u64,
    extended: bool,
    prefix: &'a str,
}

impl DurationParser<'_> {
    fn quote(&self, text: &str) -> String {
        // std time.ParseDuration quotes with time.quote (every byte of a non-ASCII rune as \xNN), the xtime copy with
        // strconv.Quote
        if self.prefix.is_empty() { quote(text) } else { time_quote(text) }
    }

    fn invalid(&self) -> String {
        format!("{}invalid duration {}", self.prefix, self.quote(self.orig))
    }

    /// Consumes `[0-9]*(\.[0-9]*)?`.
    fn number(&self, input: &mut &[u8]) -> std::result::Result<DurationNumber, String> {
        // The next character must be [0-9.]
        if !(input[0] == b'.' || input[0].is_ascii_digit()) {
            return Err(self.invalid());
        }
        // Consume [0-9]*
        let pl = input.len();
        let (int, n) = leading_int(input, self.limit).ok_or_else(|| self.invalid())?;
        *input = &input[n..];
        let pre = pl != input.len(); // whether we consumed anything before a period
        // Consume (\.[0-9]*)?
        let mut post = false;
        let (mut frac, mut scale) = (0u64, 1.0f64);
        if input.first() == Some(&b'.') {
            *input = &input[1..];
            let pl = input.len();
            let (ff, sc, n) = leading_fraction(input, self.limit);
            (frac, scale) = (ff, sc);
            *input = &input[n..];
            post = pl != input.len();
        }
        if !pre && !post {
            // no digits (e.g. ".s" or "-.s")
            return Err(self.invalid());
        }
        Ok(DurationNumber { int, frac, scale })
    }

    /// Consumes the unit and returns its size in nanoseconds.
    fn unit(&self, input: &mut &[u8]) -> std::result::Result<u64, String> {
        let i = input.iter().position(|&byte| byte == b'.' || byte.is_ascii_digit()).unwrap_or(input.len());
        if i == 0 {
            return Err(format!("{}missing unit in duration {}", self.prefix, self.quote(self.orig)));
        }
        let unit = String::from_utf8_lossy(&input[..i]).into_owned();
        *input = &input[i..];
        unit_of(&unit, self.extended).ok_or_else(|| {
            format!("{}unknown unit {} in duration {}", self.prefix, self.quote(&unit), self.quote(self.orig))
        })
    }

    /// One `number unit` component in nanoseconds.
    fn component(&self, input: &mut &[u8]) -> std::result::Result<u64, String> {
        let DurationNumber { int, frac, scale } = self.number(input)?;
        let unit = self.unit(input)?;
        if int > self.limit / unit {
            // overflow
            return Err(self.invalid());
        }
        let mut scaled = int * unit;
        if frac > 0 {
            // float64 is needed to be nanosecond accurate for fractions of hours.
            // v >= 0 && (f*unit/scale) <= 3.6e+12 (ns/h, h is the largest unit)
            scaled += ((frac as f64) * ((unit as f64) / scale)) as u64;
            if scaled > self.limit {
                // overflow
                return Err(self.invalid());
            }
        }
        Ok(scaled)
    }
}

/// parse_duration_wire parses a duration string `[-+]?([0-9]*(\.[0-9]*)?[a-z]+)+` into nanoseconds.
/// `prefix` is put in front of the error texts ("time: " for the std function, "" for xtime).
pub fn parse_duration_wire(orig: &str, limit: u64, extended: bool, prefix: &str) -> std::result::Result<i64, String> {
    let parser = DurationParser { orig, limit, extended, prefix };
    let mut remaining = orig.as_bytes();
    let mut total: u64 = 0;
    let mut neg = false;
    // Consume [-+]?
    if let Some(&byte) = remaining.first()
        && (byte == b'-' || byte == b'+')
    {
        neg = byte == b'-';
        remaining = &remaining[1..];
    }
    // Special case: if all that is left is "0", this is zero.
    if remaining == b"0" {
        return Ok(0);
    }
    if remaining.is_empty() {
        return Err(parser.invalid());
    }
    while !remaining.is_empty() {
        total += parser.component(&mut remaining)?;
        if total > limit {
            // overflow
            return Err(parser.invalid());
        }
    }
    if neg {
        return Ok((total as i64).wrapping_neg());
    }
    if total > (1u64 << 63) - 1 {
        return Err(parser.invalid());
    }
    Ok(total as i64)
}

// time.quote of the time package: control characters and every byte of a non-ASCII rune are written \xNN, `"` and `\` are
// escaped, everything else is kept.
pub(crate) fn time_quote(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for character in text.chars() {
        if character as u32 >= 0x80 || (character as u32) < 0x20 {
            let mut buffer = [0u8; 4];
            for byte in character.encode_utf8(&mut buffer).bytes() {
                out.push_str(&format!("\\x{:02x}", byte));
            }
        } else {
            if character == '"' || character == '\\' {
                out.push('\\');
            }
            out.push(character);
        }
    }
    out.push('"');
    out
}

// strconv.Quote (control characters are escaped, other runes are kept).
pub fn quote(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for character in text.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{7}' => out.push_str("\\a"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{b}' => out.push_str("\\v"),
            character if (character as u32) < 0x20 || character as u32 == 0x7f => out.push_str(&format!("\\x{:02x}", character as u32)),
            character if character.is_control() => out.push_str(&format!("\\u{:04x}", character as u32)),
            character => out.push(character),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
#[path = "duration_syntax_tests.rs"]
mod duration_syntax_tests;
