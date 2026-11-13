//! silo-pkg shim `xtime` (owner: G5) -- github.com/pgsty/silo-pkg/v3/xtime
//! Duration with day ("d"), week ("w") and year ("y") units, used by batch job YAML.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)]
use crate::prelude::*;
use std::fmt;

const DAY: u128 = 24 * 3600 * 1_000_000_000;
const WEEK: u128 = 7 * DAY;
const YEAR: u128 = 365 * DAY;

/// Duration is a wrapper around time.Duration that supports YAML/JSON (un)marshalling
/// with extended units.
#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Duration(pub std::time::Duration);

impl fmt::Debug for Duration {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.String())
    }
}
impl fmt::Display for Duration {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.String())
    }
}

impl From<std::time::Duration> for Duration {
    fn from(d: std::time::Duration) -> Self {
        Duration(d)
    }
}
impl From<Duration> for std::time::Duration {
    fn from(d: Duration) -> Self {
        d.0
    }
}

impl Duration {
    /// D returns the std Duration value.
    pub fn D(&self) -> std::time::Duration {
        self.0
    }

    pub fn String(&self) -> String {
        super::time::DurationString(self.0)
    }

    pub fn IsZero(&self) -> bool {
        self.0.is_zero()
    }

    pub fn MarshalYAML(&self) -> String {
        self.String()
    }

    pub fn UnmarshalYAML(&mut self, s: &str) -> Result<()> {
        *self = ParseDuration(s)?;
        Ok(())
    }

    pub fn MarshalJSON(&self) -> Result<Vec<u8>> {
        Ok(serde_json::to_vec(&self.String())?)
    }

    pub fn UnmarshalJSON(&mut self, data: &[u8]) -> Result<()> {
        let v: serde_json::Value = serde_json::from_slice(data)?;
        *self = match v {
            serde_json::Value::String(s) => ParseDuration(&s)?,
            serde_json::Value::Number(n) => Duration(std::time::Duration::from_nanos(n.as_u64().unwrap_or(0))),
            _ => return Err(anyhow!("invalid duration")),
        };
        Ok(())
    }
}

/// ParseDuration parses a duration string. In addition to Go's units it accepts
/// "d" (24h), "w" (7d) and "y" (365d).
pub fn ParseDuration(s: &str) -> Result<Duration> {
    let orig = s;
    let s = s.trim();
    if s.is_empty() {
        return Err(anyhow!("invalid duration {:?}", orig));
    }
    // Fast path: plain Go duration.
    if let Ok(d) = super::time::ParseDuration(s) {
        return Ok(Duration(d));
    }
    let mut i = 0usize;
    let mut total: u128 = 0;
    while i < s.len() {
        let (num, unit, next) = nextDurationComponent(s, i, orig)?;
        i = next;
        total += (num * unit as f64) as u128;
    }
    Ok(Duration(std::time::Duration::from_nanos(total as u64)))
}

/// nextDurationComponent - scans `<number><unit>` at `i`; returns (number, nanoseconds per unit, next index).
fn nextDurationComponent(s: &str, i: usize, orig: &str) -> Result<(f64, u128, usize)> {
    let b = s.as_bytes();
    let isNum = |c: u8| c.is_ascii_digit() || c == b'.';
    let mut i = i;
    let ns = i;
    while i < b.len() && isNum(b[i]) {
        i += 1;
    }
    if ns == i {
        return Err(anyhow!("invalid duration {:?}", orig));
    }
    let num: f64 = s[ns..i].parse().map_err(|_| anyhow!("invalid duration {:?}", orig))?;
    let us = i;
    while i < b.len() && !isNum(b[i]) {
        i += 1;
    }
    Ok((num, durationUnitNanos(&s[us..i], orig)?, i))
}

/// durationUnitNanos - nanoseconds in one `u`; besides Go's units "d" (24h), "w" (7d) and "y" (365d).
fn durationUnitNanos(u: &str, orig: &str) -> Result<u128> {
    Ok(match u {
        "ns" => 1,
        "us" | "\u{00b5}s" | "\u{03bc}s" => 1_000,
        "ms" => 1_000_000,
        "s" => 1_000_000_000,
        "m" => 60 * 1_000_000_000,
        "h" => 3600 * 1_000_000_000,
        "d" => DAY,
        "w" => WEEK,
        "y" => YEAR,
        "" => return Err(anyhow!("missing unit in duration {:?}", orig)),
        u => return Err(anyhow!("unknown unit {:?} in duration {:?}", u, orig)),
    })
}

impl serde::Serialize for Duration {
    fn serialize<S: serde::Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.serialize_str(&self.String())
    }
}

impl<'de> serde::Deserialize<'de> for Duration {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Raw {
            S(String),
            N(u64),
        }
        match Raw::deserialize(d)? {
            Raw::S(s) => ParseDuration(&s).map_err(serde::de::Error::custom),
            Raw::N(n) => Ok(Duration(std::time::Duration::from_nanos(n))),
        }
    }
}
