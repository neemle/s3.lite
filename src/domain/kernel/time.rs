//! silo-pkg shim `time` (owner: G5) -- github.com/pgsty/silo-pkg/v3/time
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)]
use crate::prelude::*;

/// Go's time.ParseDuration returning signed nanoseconds. Accepts a sequence of
/// decimal numbers, each with optional fraction and a unit suffix, such as
/// "300ms", "-1.5h" or "2h45m". Valid time units are "ns", "us" (or "µs"), "ms", "s", "m", "h".
pub fn ParseDurationNanos(s: &str) -> Result<i128> {
    // [-+]?([0-9]*(\.[0-9]*)?[a-z]+)+
    let orig = s;
    let mut s = s;
    let mut neg = false;
    if !s.is_empty() {
        let c = s.as_bytes()[0];
        if c == b'-' || c == b'+' {
            neg = c == b'-';
            s = &s[1..];
        }
    }
    // Special case: if all that is left is "0", this is zero.
    if s == "0" {
        return Ok(0);
    }
    if s.is_empty() {
        return Err(anyhow!("time: invalid duration {:?}", orig));
    }
    let mut total: i128 = 0;
    let mut frac_total_ns: f64 = 0.0;
    let b = s.as_bytes();
    let mut i = 0usize;
    while i < b.len() {
        // The next character must be [0-9.]
        if !(b[i] == b'.' || b[i].is_ascii_digit()) {
            return Err(anyhow!("time: invalid duration {:?}", orig));
        }
        // Consume [0-9]*
        let pl = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        let pre = &s[pl..i];
        let mut post = "";
        if i < b.len() && b[i] == b'.' {
            i += 1;
            let ps = i;
            while i < b.len() && b[i].is_ascii_digit() {
                i += 1;
            }
            post = &s[ps..i];
        }
        if pre.is_empty() && post.is_empty() {
            return Err(anyhow!("time: invalid duration {:?}", orig));
        }
        // Consume unit.
        let us = i;
        while i < b.len() && b[i] != b'.' && !b[i].is_ascii_digit() {
            i += 1;
        }
        if us == i {
            return Err(anyhow!("time: missing unit in duration {:?}", orig));
        }
        let u = &s[us..i];
        let unit: i128 = match u {
            "ns" => 1,
            "us" | "\u{00b5}s" | "\u{03bc}s" => 1_000,
            "ms" => 1_000_000,
            "s" => 1_000_000_000,
            "m" => 60 * 1_000_000_000,
            "h" => 3600 * 1_000_000_000,
            _ => return Err(anyhow!("time: unknown unit {:?} in duration {:?}", u, orig)),
        };
        let v: i128 = if pre.is_empty() {
            0
        } else {
            pre.parse::<i128>().map_err(|_| anyhow!("time: invalid duration {:?}", orig))?
        };
        total += v * unit;
        if !post.is_empty() {
            let f: f64 = post.parse::<u128>().map(|x| x as f64).unwrap_or(0.0) / 10f64.powi(post.len() as i32);
            frac_total_ns += f * unit as f64;
        }
    }
    total += frac_total_ns as i128;
    if total > i64::MAX as i128 {
        return Err(anyhow!("time: invalid duration {:?}", orig));
    }
    Ok(if neg { -total } else { total })
}

/// ParseDuration parses a duration string (Go syntax). Negative durations are an error here
/// since std::time::Duration cannot represent them.
pub fn ParseDuration(s: &str) -> Result<Duration> {
    let n = ParseDurationNanos(s)?;
    if n < 0 {
        return Err(anyhow!("time: negative duration {:?}", s));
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
