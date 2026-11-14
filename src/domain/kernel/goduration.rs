//! Exact port of Go's `time.ParseDuration` (and of the identical parser silo-pkg/xtime falls back to with the extra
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

/// parse_duration_go parses a duration string `[-+]?([0-9]*(\.[0-9]*)?[a-z]+)+` into nanoseconds.
/// `prefix` is put in front of the error texts ("time: " for the std function, "" for xtime).
pub fn parse_duration_go(orig: &str, limit: u64, extended: bool, prefix: &str) -> std::result::Result<i64, String> {
    // std time.ParseDuration quotes with time.quote (every byte of a non-ASCII rune as \xNN), the xtime copy with strconv.Quote
    let quote = |s: &str| if prefix.is_empty() { quote(s) } else { time_quote(s) };
    let invalid = || format!("{}invalid duration {}", prefix, quote(orig));
    let mut s = orig.as_bytes();
    let mut d: u64 = 0;
    let mut neg = false;
    // Consume [-+]?
    if !s.is_empty() {
        let c = s[0];
        if c == b'-' || c == b'+' {
            neg = c == b'-';
            s = &s[1..];
        }
    }
    // Special case: if all that is left is "0", this is zero.
    if s == b"0" {
        return Ok(0);
    }
    if s.is_empty() {
        return Err(invalid());
    }
    while !s.is_empty() {
        // The next character must be [0-9.]
        if !(s[0] == b'.' || s[0].is_ascii_digit()) {
            return Err(invalid());
        }
        // Consume [0-9]*
        let pl = s.len();
        let (mut v, n) = leading_int(s, limit).ok_or_else(invalid)?;
        s = &s[n..];
        let pre = pl != s.len(); // whether we consumed anything before a period
        // Consume (\.[0-9]*)?
        let mut post = false;
        let (mut f, mut scale) = (0u64, 1.0f64);
        if !s.is_empty() && s[0] == b'.' {
            s = &s[1..];
            let pl = s.len();
            let (ff, sc, n) = leading_fraction(s, limit);
            f = ff;
            scale = sc;
            s = &s[n..];
            post = pl != s.len();
        }
        if !pre && !post {
            // no digits (e.g. ".s" or "-.s")
            return Err(invalid());
        }
        // Consume unit.
        let mut i = 0;
        while i < s.len() {
            let c = s[i];
            if c == b'.' || c.is_ascii_digit() {
                break;
            }
            i += 1;
        }
        if i == 0 {
            return Err(format!("{}missing unit in duration {}", prefix, quote(orig)));
        }
        let u = String::from_utf8_lossy(&s[..i]).into_owned();
        s = &s[i..];
        let unit = match unit_of(&u, extended) {
            Some(u) => u,
            None => return Err(format!("{}unknown unit {} in duration {}", prefix, quote(&u), quote(orig))),
        };
        if v > limit / unit {
            // overflow
            return Err(invalid());
        }
        v *= unit;
        if f > 0 {
            // float64 is needed to be nanosecond accurate for fractions of hours.
            // v >= 0 && (f*unit/scale) <= 3.6e+12 (ns/h, h is the largest unit)
            v += ((f as f64) * ((unit as f64) / scale)) as u64;
            if v > limit {
                // overflow
                return Err(invalid());
            }
        }
        d += v;
        if d > limit {
            // overflow
            return Err(invalid());
        }
    }
    if neg {
        return Ok((d as i64).wrapping_neg());
    }
    if d > (1u64 << 63) - 1 {
        return Err(invalid());
    }
    Ok(d as i64)
}

// time.quote of the time package: control characters and every byte of a non-ASCII rune are written \xNN, `"` and `\` are
// escaped, everything else is kept.
pub fn time_quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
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
pub fn quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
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
