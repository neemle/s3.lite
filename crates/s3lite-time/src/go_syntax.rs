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

fn unit_of(u: &str, extended: bool) -> Option<u64> {
    if let Some((_, v)) = STD_UNITS.iter().find(|(n, _)| *n == u) {
        return Some(*v);
    }
    if extended {
        match u {
            "d" => return Some(DAY_NS),
            "w" => return Some(7 * DAY_NS),
            _ => {}
        }
    }
    None
}

// leadingInt consumes the leading [0-9]* from s. None = overflow.
fn leading_int(s: &[u8], limit: u64) -> Option<(u64, usize)> {
    let mut x: u64 = 0;
    let mut i = 0;
    while i < s.len() {
        let c = s[i];
        if !c.is_ascii_digit() {
            break;
        }
        if x > limit / 10 {
            return None;
        }
        x = x * 10 + (c - b'0') as u64;
        if x > limit {
            return None;
        }
        i += 1;
    }
    Some((x, i))
}

// leadingFraction consumes the leading [0-9]* from s; it just stops accumulating precision on overflow.
fn leading_fraction(s: &[u8], limit: u64) -> (u64, f64, usize) {
    let mut x: u64 = 0;
    let mut scale: f64 = 1.0;
    let mut overflow = false;
    let mut i = 0;
    while i < s.len() {
        let c = s[i];
        if !c.is_ascii_digit() {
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
        let y = x * 10 + (c - b'0') as u64;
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

/// Context of one `parse_duration_go` call: the original text and the error flavour.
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
    fn number(&self, s: &mut &[u8]) -> std::result::Result<DurationNumber, String> {
        // The next character must be [0-9.]
        if !(s[0] == b'.' || s[0].is_ascii_digit()) {
            return Err(self.invalid());
        }
        // Consume [0-9]*
        let pl = s.len();
        let (int, n) = leading_int(s, self.limit).ok_or_else(|| self.invalid())?;
        *s = &s[n..];
        let pre = pl != s.len(); // whether we consumed anything before a period
        // Consume (\.[0-9]*)?
        let mut post = false;
        let (mut frac, mut scale) = (0u64, 1.0f64);
        if s.first() == Some(&b'.') {
            *s = &s[1..];
            let pl = s.len();
            let (ff, sc, n) = leading_fraction(s, self.limit);
            (frac, scale) = (ff, sc);
            *s = &s[n..];
            post = pl != s.len();
        }
        if !pre && !post {
            // no digits (e.g. ".s" or "-.s")
            return Err(self.invalid());
        }
        Ok(DurationNumber { int, frac, scale })
    }

    /// Consumes the unit and returns its size in nanoseconds.
    fn unit(&self, s: &mut &[u8]) -> std::result::Result<u64, String> {
        let i = s.iter().position(|&c| c == b'.' || c.is_ascii_digit()).unwrap_or(s.len());
        if i == 0 {
            return Err(format!("{}missing unit in duration {}", self.prefix, self.quote(self.orig)));
        }
        let u = String::from_utf8_lossy(&s[..i]).into_owned();
        *s = &s[i..];
        unit_of(&u, self.extended).ok_or_else(|| {
            format!("{}unknown unit {} in duration {}", self.prefix, self.quote(&u), self.quote(self.orig))
        })
    }

    /// One `number unit` component in nanoseconds.
    fn component(&self, s: &mut &[u8]) -> std::result::Result<u64, String> {
        let DurationNumber { int, frac, scale } = self.number(s)?;
        let unit = self.unit(s)?;
        if int > self.limit / unit {
            // overflow
            return Err(self.invalid());
        }
        let mut v = int * unit;
        if frac > 0 {
            // float64 is needed to be nanosecond accurate for fractions of hours.
            // v >= 0 && (f*unit/scale) <= 3.6e+12 (ns/h, h is the largest unit)
            v += ((frac as f64) * ((unit as f64) / scale)) as u64;
            if v > self.limit {
                // overflow
                return Err(self.invalid());
            }
        }
        Ok(v)
    }
}

/// parse_duration_go parses a duration string `[-+]?([0-9]*(\.[0-9]*)?[a-z]+)+` into nanoseconds.
/// `prefix` is put in front of the error texts ("time: " for the std function, "" for xtime).
pub fn parse_duration_go(orig: &str, limit: u64, extended: bool, prefix: &str) -> std::result::Result<i64, String> {
    let parser = DurationParser { orig, limit, extended, prefix };
    let mut s = orig.as_bytes();
    let mut d: u64 = 0;
    let mut neg = false;
    // Consume [-+]?
    if let Some(&c) = s.first()
        && (c == b'-' || c == b'+')
    {
        neg = c == b'-';
        s = &s[1..];
    }
    // Special case: if all that is left is "0", this is zero.
    if s == b"0" {
        return Ok(0);
    }
    if s.is_empty() {
        return Err(parser.invalid());
    }
    while !s.is_empty() {
        d += parser.component(&mut s)?;
        if d > limit {
            // overflow
            return Err(parser.invalid());
        }
    }
    if neg {
        return Ok((d as i64).wrapping_neg());
    }
    if d > (1u64 << 63) - 1 {
        return Err(parser.invalid());
    }
    Ok(d as i64)
}

// time.quote of the time package: control characters and every byte of a non-ASCII rune are written \xNN, `"` and `\` are
// escaped, everything else is kept.
pub(crate) fn time_quote(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        if c as u32 >= 0x80 || (c as u32) < 0x20 {
            let mut b = [0u8; 4];
            for byte in c.encode_utf8(&mut b).bytes() {
                out.push_str(&format!("\\x{:02x}", byte));
            }
        } else {
            if c == '"' || c == '\\' {
                out.push('\\');
            }
            out.push(c);
        }
    }
    out.push('"');
    out
}

// strconv.Quote (control characters are escaped, other runes are kept).
pub fn quote(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{7}' => out.push_str("\\a"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{b}' => out.push_str("\\v"),
            c if (c as u32) < 0x20 || c as u32 == 0x7f => out.push_str(&format!("\\x{:02x}", c as u32)),
            c if c.is_control() => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
