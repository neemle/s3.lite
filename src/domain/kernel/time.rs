//! silo-pkg shim `time` (owner: G5) -- github.com/pgsty/silo-pkg/v3/time
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;

/// Go's time.ParseDuration returning signed nanoseconds: `[-+]?([0-9]*(\.[0-9]*)?[a-z]+)+` with the units "ns", "us" (or
/// "\u{b5}s" / "\u{3bc}s"), "ms", "s", "m", "h" (the exact port in `goduration`: overflow rules and error texts included).
pub fn ParseDurationNanos(s: &str) -> Result<i128> {
    use super::goduration::{parse_duration_go, LIMIT_STD};
    parse_duration_go(s, LIMIT_STD, false, "time: ").map(|n| n as i128).map_err(|e| anyhow!("{}", e))
}

/// strconv.Quote, as the duration error texts print the offending text.
pub use super::goduration::quote as GoQuote;

/// ParseDuration parses a duration string (Go syntax). Negative durations are an error here since std::time::Duration
/// cannot represent them; `pkg::time::SignedDuration` is the type that does (`ParseSignedDuration`).
pub fn ParseDuration(s: &str) -> Result<Duration> {
    let n = ParseDurationNanos(s)?;
    if n < 0 {
        return Err(anyhow!("time: negative duration {} is not representable", super::goduration::quote(s)));
    }
    Ok(Duration::from_nanos(n as u64))
}

/// DurationString formats a duration the way Go's Duration.String() does ("1h2m3.5s").
pub fn DurationString(d: Duration) -> String {
    let total = d.as_nanos();
    if total == 0 {
        return "0s".to_string();
    }
    if total < 1_000_000_000 {
        // Sub-second: use ns, µs, ms.
        let (unit, div, prec): (&str, u128, usize) = if total < 1_000 {
            ("ns", 1, 0)
        } else if total < 1_000_000 {
            ("\u{00b5}s", 1_000, 3)
        } else {
            ("ms", 1_000_000, 6)
        };
        return fmtFrac(total, div, prec) + unit;
    }
    let secs_total = total / 1_000_000_000;
    let ns_rem = total % 1_000_000_000;
    let h = secs_total / 3600;
    let m = (secs_total % 3600) / 60;
    let s = secs_total % 60;
    let mut out = String::new();
    if h > 0 {
        out.push_str(&format!("{}h", h));
    }
    if h > 0 || m > 0 {
        out.push_str(&format!("{}m", m));
    }
    let sec_part = fmtFrac(s * 1_000_000_000 + ns_rem, 1_000_000_000, 9);
    out.push_str(&sec_part);
    out.push('s');
    out
}

fn fmtFrac(v: u128, div: u128, prec: usize) -> String {
    let whole = v / div;
    let frac = v % div;
    if prec == 0 || frac == 0 {
        return whole.to_string();
    }
    let mut fs = format!("{:0width$}", frac, width = prec);
    while fs.ends_with('0') {
        fs.pop();
    }
    format!("{}.{}", whole, fs)
}

// ---------------------------------------------------------------------------------------------------------------------
// time.Duration as Go has it (DOS-83)
//
// `std::time::Duration` is unsigned, so a value such as `-5s`, which `time.ParseDuration` accepts, cannot be held by it and the
// port had to reject it. `SignedDuration` keeps Go's arithmetic and texts (ParseDuration errors, String, Abs, Truncate, Round with
// their saturation rules) for the places where the sign is part of the behaviour: flag and config values that Go parses with
// `time.ParseDuration` and then compares with zero, passes to `context.WithTimeout`, or prints back.
// ---------------------------------------------------------------------------------------------------------------------

/// time.Duration (JSON: the integer nanosecond count, like Go)
#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct SignedDuration(pub i64);

const SECOND: i64 = 1_000_000_000;
const MINUTE: i64 = 60 * SECOND;
const HOUR: i64 = 60 * MINUTE;

impl std::fmt::Debug for SignedDuration {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.String())
    }
}

impl std::fmt::Display for SignedDuration {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.String())
    }
}

impl From<Duration> for SignedDuration {
    /// A std duration beyond the int64 nanosecond range is the largest Go duration (Go has no larger value to hold).
    fn from(d: Duration) -> SignedDuration {
        SignedDuration(i64::try_from(d.as_nanos()).unwrap_or(i64::MAX))
    }
}

impl SignedDuration {
    pub const MIN: SignedDuration = SignedDuration(i64::MIN);
    pub const MAX: SignedDuration = SignedDuration(i64::MAX);
    pub const ZERO: SignedDuration = SignedDuration(0);

    /// Nanoseconds returns the duration as an integer nanosecond count.
    pub fn Nanoseconds(self) -> i64 {
        self.0
    }

    pub fn Microseconds(self) -> i64 {
        self.0 / 1_000
    }

    pub fn Milliseconds(self) -> i64 {
        self.0 / 1_000_000
    }

    /// Seconds returns the duration as a floating point number of seconds.
    pub fn Seconds(self) -> f64 {
        let (sec, nsec) = (self.0 / SECOND, self.0 % SECOND);
        sec as f64 + nsec as f64 / 1e9
    }

    pub fn Minutes(self) -> f64 {
        let (min, nsec) = (self.0 / MINUTE, self.0 % MINUTE);
        min as f64 + nsec as f64 / (60.0 * 1e9)
    }

    pub fn Hours(self) -> f64 {
        let (h, nsec) = (self.0 / HOUR, self.0 % HOUR);
        h as f64 + nsec as f64 / (60.0 * 60.0 * 1e9)
    }

    /// Abs returns the absolute value; the most negative duration (whose negation overflows) gives the largest one.
    pub fn Abs(self) -> SignedDuration {
        match self.0 {
            d if d >= 0 => self,
            i64::MIN => SignedDuration::MAX,
            d => SignedDuration(-d),
        }
    }

    /// Truncate rounds towards zero to a multiple of m (m <= 0 returns d unchanged).
    pub fn Truncate(self, m: SignedDuration) -> SignedDuration {
        if m.0 <= 0 {
            return self;
        }
        SignedDuration(self.0 - self.0 % m.0)
    }

    /// Round rounds to the nearest multiple of m, halfway values away from zero; a result that overflows is
    /// the largest / smallest duration.
    pub fn Round(self, m: SignedDuration) -> SignedDuration {
        if m.0 <= 0 {
            return self;
        }
        let d = self.0;
        let mut r = d % m.0;
        if d < 0 {
            r = r.wrapping_neg();
            if lessThanHalf(r, m.0) {
                return SignedDuration(d + r);
            }
            // int64 arithmetic wraps in Go; a wrapped result is how an overflow shows
            let d1 = d.wrapping_sub(m.0).wrapping_add(r);
            return if d1 < d { SignedDuration(d1) } else { SignedDuration::MIN };
        }
        if lessThanHalf(r, m.0) {
            return SignedDuration(d - r);
        }
        let d1 = d.wrapping_add(m.0).wrapping_sub(r);
        if d1 > d {
            SignedDuration(d1)
        } else {
            SignedDuration::MAX
        }
    }

    pub fn IsNegative(self) -> bool {
        self.0 < 0
    }

    /// The same duration as a std duration; `None` for a negative one, which std cannot hold.
    pub fn TryStd(self) -> Option<Duration> {
        (self.0 >= 0).then(|| Duration::from_nanos(self.0 as u64))
    }

    /// The std duration for consumers that treat a negative duration like zero (a sleep, a timer, a deadline that
    /// already passed: Go returns at once for both).
    pub fn Std(self) -> Duration {
        self.TryStd().unwrap_or(Duration::ZERO)
    }

    /// The std duration for a timeout or deadline that Go treats as "already expired" when it is negative (and as "no
    /// limit" when it is zero): a negative value becomes the smallest positive std duration instead of zero.
    pub fn StdDeadline(self) -> Duration {
        if self.0 < 0 {
            return Duration::from_nanos(1);
        }
        Duration::from_nanos(self.0 as u64)
    }

    /// String returns the duration as Go prints it: "72h3m0.5s", "1.5ms", "-5s", "0s".
    pub fn String(self) -> String {
        signedString(self.0)
    }
}

// lessThanHalf reports whether x+x < y but avoids overflow, assuming x and y are both positive (Duration.Round).
fn lessThanHalf(x: i64, y: i64) -> bool {
    (x as u64).wrapping_add(x as u64) < y as u64
}

/// ParseSignedDuration is `time.ParseDuration`: `[-+]?([0-9]*(\.[0-9]*)?[a-z]+)+` with the units ns, us (or µs / μs), ms, s, m
/// and h, the same overflow rules and the same error texts ("time: invalid duration \"x\"", "time: missing unit in
/// duration ...", "time: unknown unit ... in duration ...").
pub fn ParseSignedDuration(s: &str) -> Result<SignedDuration> {
    use super::goduration::{parse_duration_go, LIMIT_STD};
    parse_duration_go(s, LIMIT_STD, false, "time: ").map(SignedDuration).map_err(|e| anyhow!("{}", e))
}

// Duration.String of a signed value: the magnitude as the unsigned formatter prints it, behind a minus sign
fn signedString(n: i64) -> String {
    let s = DurationString(Duration::from_nanos(n.unsigned_abs()));
    if n < 0 {
        format!("-{}", s)
    } else {
        s
    }
}
