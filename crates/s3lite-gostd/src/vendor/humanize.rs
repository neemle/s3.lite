//! vendor shim `humanize` (owner: G4) -- stand-in for github.com/dustin/go-humanize.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;

// IEC Sizes. Typed i64 because the Go call sites mostly use them as untyped constants in int64 context
// (callers cast with `as u64` / `as i64` where needed).
pub const Byte: i64 = 1;
pub const KiByte: i64 = Byte * 1024;
pub const MiByte: i64 = KiByte * 1024;
pub const GiByte: i64 = MiByte * 1024;
pub const TiByte: i64 = GiByte * 1024;
pub const PiByte: i64 = TiByte * 1024;
pub const EiByte: i64 = PiByte * 1024;

// SI Sizes.
pub const IByte: i64 = 1;
pub const KByte: i64 = IByte * 1000;
pub const MByte: i64 = KByte * 1000;
pub const GByte: i64 = MByte * 1000;
pub const TByte: i64 = GByte * 1000;
pub const PByte: i64 = TByte * 1000;
pub const EByte: i64 = PByte * 1000;

/// Helper trait so that every integer type can be passed where Go takes `int`/`uint64`/`int64`.
pub trait IntLike: Copy {
    fn to_i128(self) -> i128;
}
macro_rules! intlike {
    ($($t:ty),*) => { $( impl IntLike for $t { fn to_i128(self) -> i128 { self as i128 } } )* };
}
intlike!(i8, i16, i32, i64, isize, u8, u16, u32, u64, usize, i128);

fn logn(n: f64, b: f64) -> f64 {
    n.ln() / b.ln()
}

fn countDigits(mut n: i64) -> i32 {
    let mut digits = 0;
    while n != 0 {
        n /= 10;
        digits += 1;
    }
    digits
}

// humanateBytes of go-humanize v1.1.0: `minDigits` significant digits are shown.
fn humanateBytes(s: u64, base: f64, minDigits: i32, sizes: &[&str]) -> String {
    if s < 10 {
        return format!("{} B", s);
    }
    let e = logn(s as f64, base).floor();
    let suffix = sizes[e as usize];
    let mut val = s as f64 / base.powf(e);

    let intDigits = countDigits(val as i64);
    let mut digits = (minDigits - intDigits).max(0);
    let rounding = 10f64.powi(digits);
    val = (val * rounding + 0.5).floor() / rounding;

    let newIntDigits = countDigits(val as i64);
    if newIntDigits > intDigits {
        digits = (digits - (newIntDigits - intDigits)).max(0);
    }
    format!("{:.*} {}", digits as usize, val, suffix)
}

const siSizes: [&str; 7] = ["B", "kB", "MB", "GB", "TB", "PB", "EB"];
const iecSizes: [&str; 7] = ["B", "KiB", "MiB", "GiB", "TiB", "PiB", "EiB"];

/// Bytes produces a human readable representation of an SI size.
/// Bytes(82854982) -> 83 MB
pub fn Bytes<T: IntLike>(s: T) -> String {
    humanateBytes(s.to_i128().max(0) as u64, 1000.0, 2, &siSizes)
}

/// BytesN is like Bytes but shows at least n significant digits.
pub fn BytesN<T: IntLike>(s: T, n: i32) -> String {
    humanateBytes(s.to_i128().max(0) as u64, 1000.0, n, &siSizes)
}

/// IBytes produces a human readable representation of an IEC size.
/// IBytes(82854982) -> 79 MiB
pub fn IBytes<T: IntLike>(s: T) -> String {
    humanateBytes(s.to_i128().max(0) as u64, 1024.0, 2, &iecSizes)
}

/// IBytesN is like IBytes but shows at least n significant digits.
pub fn IBytesN<T: IntLike>(s: T, n: i32) -> String {
    humanateBytes(s.to_i128().max(0) as u64, 1024.0, n, &iecSizes)
}

fn bytesSizeTable(name: &str) -> Option<u64> {
    Some(match name {
        "b" | "" => Byte as u64,
        "kib" | "ki" => KiByte as u64,
        "kb" | "k" => KByte as u64,
        "mib" | "mi" => MiByte as u64,
        "mb" | "m" => MByte as u64,
        "gib" | "gi" => GiByte as u64,
        "gb" | "g" => GByte as u64,
        "tib" | "ti" => TiByte as u64,
        "tb" | "t" => TByte as u64,
        "pib" | "pi" => PiByte as u64,
        "pb" | "p" => PByte as u64,
        "eib" | "ei" => EiByte as u64,
        "eb" | "e" => EByte as u64,
        _ => return None,
    })
}

/// ParseBytes parses a string representation of bytes into the number of bytes it represents.
/// ParseBytes("42 MB") -> 42000000, nil
/// ParseBytes("42 mib") -> 44040192, nil
pub fn ParseBytes(s: &str) -> Result<u64> {
    let mut lastDigit = 0usize;
    let mut hasComma = false;
    for (i, r) in s.char_indices() {
        if !(r.is_ascii_digit() || r == '.' || r == ',') {
            break;
        }
        if r == ',' {
            hasComma = true;
        }
        lastDigit = i + r.len_utf8();
    }
    let mut num = s[..lastDigit].to_string();
    if hasComma {
        num = num.replace(',', "");
    }
    let f: f64 = num
        .parse::<f64>()
        .map_err(|_| anyhow!("strconv.ParseFloat: parsing {:?}: invalid syntax", num))?;
    let extra = s[lastDigit..].trim().to_lowercase();
    if let Some(m) = bytesSizeTable(&extra) {
        // v1.1.0: an integer without a fraction is multiplied exactly (bits.Mul64), not through float64.
        if !num.contains('.') {
            if let Ok(v) = num.parse::<u64>() {
                return match v.checked_mul(m) {
                    Some(r) => Ok(r),
                    None => Err(anyhow!("too large: {}", s)),
                };
            }
        }
        let f = f * (m as f64);
        if f >= u64::MAX as f64 {
            return Err(anyhow!("too large: {}", s));
        }
        return Ok(f as u64);
    }
    Err(anyhow!("unhandled size name: {}", extra))
}

/// Ordinal gives you the input number in a rank/ordinal format.
/// Ordinal(3) -> 3rd
pub fn Ordinal<T: IntLike>(x: T) -> String {
    let x = x.to_i128();
    let mut suffix = "th";
    match x % 10 {
        1 => {
            if x % 100 != 11 {
                suffix = "st"
            }
        }
        2 => {
            if x % 100 != 12 {
                suffix = "nd"
            }
        }
        3 => {
            if x % 100 != 13 {
                suffix = "rd"
            }
        }
        _ => {}
    }
    format!("{}{}", x, suffix)
}

/// Comma produces a string form of the given number in base 10 with commas after every three orders of magnitude.
/// Comma(834142) -> 834,142
pub fn Comma<T: IntLike>(v: T) -> String {
    let v = v.to_i128();
    let neg = v < 0;
    let digits = v.unsigned_abs().to_string();
    let mut out = String::new();
    let n = digits.len();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (n - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    if neg {
        format!("-{}", out)
    } else {
        out
    }
}

fn stripTrailingZeros(s: &str) -> String {
    if !s.contains('.') {
        return s.to_string();
    }
    let b = s.as_bytes();
    let mut offset = b.len() - 1;
    while offset > 0 {
        if b[offset] == b'.' {
            offset -= 1;
            break;
        }
        if b[offset] != b'0' {
            break;
        }
        offset -= 1;
    }
    s[..offset + 1].to_string()
}

fn stripTrailingDigits(s: &str, digits: i32) -> String {
    if let Some(i) = s.find('.') {
        if digits <= 0 {
            return s[..i].to_string();
        }
        let i = i + 1;
        if digits as usize >= s.len() - i {
            return s.to_string();
        }
        return s[..i + digits as usize].to_string();
    }
    s.to_string()
}

/// Ftoa converts a float to a string with no trailing zeros (go-humanize v1.1.0: 6 decimals, trailing zeros stripped).
pub fn Ftoa(num: f64) -> String {
    stripTrailingZeros(&format!("{:.6}", num))
}

/// FtoaWithDigits converts a float to a string but limits (truncates) the resulting string to the given number of
/// decimal places, and no trailing zeros.
pub fn FtoaWithDigits(num: f64, digits: usize) -> String {
    stripTrailingZeros(&stripTrailingDigits(&format!("{:.6}", num), digits as i32))
}

/// Commaf produces a string form of the given number in base 10 with commas after every three orders of magnitude.
/// Commaf(834142.32) -> 834,142.32
pub fn Commaf(v: f64) -> String {
    let neg = v < 0.0;
    let s = format!("{}", v.abs());
    let (ip, fp) = match s.split_once('.') {
        Some((a, b)) => (a.to_string(), Some(b.to_string())),
        None => (s.clone(), None),
    };
    let mut out = Comma(ip.parse::<u128>().unwrap_or(0) as i128);
    if let Some(fp) = fp {
        out.push('.');
        out.push_str(&fp);
    }
    if neg {
        format!("-{}", out)
    } else {
        out
    }
}

// SI / ComputeSI (go-humanize v1.1.0: prefixes from quecto (1e-30) to quetta (1e30))
const siPrefixes: [&str; 21] = ["q", "r", "y", "z", "a", "f", "p", "n", "\u{b5}", "m", "", "k", "M", "G", "T", "P", "E", "Z", "Y", "R", "Q"];

/// ComputeSI finds the most appropriate SI prefix for the given number and returns the prefix along with the value adjusted to be within that prefix.
pub fn ComputeSI(input: f64) -> (f64, String) {
    if input == 0.0 {
        return (0.0, String::new());
    }
    let mag = input.abs();
    let mut exponent = logn(mag, 10.0).floor();
    exponent = (exponent / 3.0).floor() * 3.0;
    if exponent < -30.0 {
        exponent = -30.0;
    } else if exponent > 30.0 {
        exponent = 30.0;
    }
    let mut value = mag / 10f64.powf(exponent);
    if value == 1000.0 && exponent + 3.0 <= 30.0 {
        exponent += 3.0;
        value = mag / 10f64.powf(exponent);
    }
    value = value.copysign(input);
    (value, siPrefixes[(exponent / 3.0 + 10.0) as usize].to_string())
}

/// SI returns a string with default formatting.
/// SI(1000000, "B") -> 1 MB
pub fn SI(input: f64, unit: &str) -> String {
    let (value, prefix) = ComputeSI(input);
    format!("{} {}{}", Ftoa(value), prefix, unit)
}

/// SIWithDigits works like SI but limits the resulting string to the given number of decimal places.
pub fn SIWithDigits(input: f64, decimals: usize, unit: &str) -> String {
    let (value, prefix) = ComputeSI(input);
    format!("{} {}{}", FtoaWithDigits(value, decimals), prefix, unit)
}

// Times (nanoseconds)
pub const Second: i64 = 1_000_000_000;
pub const Minute: i64 = 60 * Second;
pub const Hour: i64 = 60 * Minute;
pub const Day: i64 = 24 * Hour;
pub const Week: i64 = 7 * Day;
pub const Month: i64 = 30 * Day;
pub const Year: i64 = 12 * Month;
pub const LongTime: i64 = 37 * Year;

/// RelTimeMagnitude struct contains the relative time magnitude (nanoseconds), format and divisor.
#[derive(Clone, Debug)]
pub struct RelTimeMagnitude {
    pub D: i64,
    pub Format: String,
    pub DivBy: i64,
}

fn mag(d: i64, f: &str, div: i64) -> RelTimeMagnitude {
    RelTimeMagnitude { D: d, Format: f.to_string(), DivBy: div }
}

pub fn defaultMagnitudes() -> Vec<RelTimeMagnitude> {
    vec![
        mag(Second, "now", Second),
        mag(2 * Second, "1 second %s", 1),
        mag(Minute, "%d seconds %s", Second),
        mag(2 * Minute, "1 minute %s", 1),
        mag(Hour, "%d minutes %s", Minute),
        mag(2 * Hour, "1 hour %s", 1),
        mag(Day, "%d hours %s", Hour),
        mag(2 * Day, "1 day %s", 1),
        mag(Week, "%d days %s", Day),
        mag(2 * Week, "1 week %s", 1),
        mag(Month, "%d weeks %s", Week),
        mag(2 * Month, "1 month %s", 1),
        mag(Year, "%d months %s", Month),
        mag(18 * Month, "1 year %s", 1),
        mag(2 * Year, "2 years %s", 1),
        mag(LongTime, "%d years %s", Year),
        mag(i64::MAX, "a long while %s", 1),
    ]
}

/// Time formats a time into a relative string.
/// Time(someT) -> "3 weeks ago"
pub fn Time<Tz: chrono::TimeZone>(then: chrono::DateTime<Tz>) -> String {
    RelTime(then, *crate::domain::kernel::gotime::Now(), "ago", "from now")
}

/// RelTime formats a time into a relative string.
pub fn RelTime<Tz: chrono::TimeZone, Tz2: chrono::TimeZone>(
    a: chrono::DateTime<Tz>,
    b: chrono::DateTime<Tz2>,
    albl: &str,
    blbl: &str,
) -> String {
    CustomRelTime(a, b, albl, blbl, &defaultMagnitudes())
}

/// CustomRelTime formats a time into a relative string, using the given magnitudes.
pub fn CustomRelTime<Tz: chrono::TimeZone, Tz2: chrono::TimeZone>(
    a: chrono::DateTime<Tz>,
    b: chrono::DateTime<Tz2>,
    albl: &str,
    blbl: &str,
    magnitudes: &[RelTimeMagnitude],
) -> String {
    let mut lbl = albl;
    let an = a.timestamp_nanos_opt().unwrap_or(0) as i128;
    let bn = b.timestamp_nanos_opt().unwrap_or(0) as i128;
    let mut diff = bn - an;
    if an > bn {
        lbl = blbl;
        diff = -diff;
    }
    let diff = diff.clamp(0, i64::MAX as i128) as i64;
    let mut n = magnitudes.partition_point(|m| m.D <= diff);
    if n >= magnitudes.len() {
        n = magnitudes.len() - 1;
    }
    let m = &magnitudes[n];
    let div = if m.DivBy == 0 { 1 } else { m.DivBy };
    m.Format.replace("%d", &(diff / div).to_string()).replace("%s", lbl)
}
