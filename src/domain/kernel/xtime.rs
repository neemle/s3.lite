//! silo-pkg shim `xtime` (owner: G5) -- github.com/pgsty/silo-pkg/v3/xtime
//! Duration with day ("d") and week ("w") units, used by batch job YAML.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;
use std::fmt;

const DAY: u128 = 24 * 3600 * 1_000_000_000;
const WEEK: u128 = 7 * DAY;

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
            serde_json::Value::String(s) if s.is_empty() => *self,
            serde_json::Value::String(s) => ParseDuration(&s)?,
            serde_json::Value::Number(n) => Duration(std::time::Duration::from_nanos(n.as_u64().unwrap_or(0))),
            _ => return Err(anyhow!("invalid duration")),
        };
        Ok(())
    }
}

/// ParseDuration parses a duration string like silo-pkg xtime: the std `time.ParseDuration` first and, when that
/// fails, the same grammar with the additional units "d" (24h) and "w" (7d) (there is no "y" unit). The error is the one
/// of the second parser (no "time: " prefix). std durations are unsigned, a negative result is an error.
pub fn ParseDuration(s: &str) -> Result<Duration> {
    use super::goduration::{parse_duration_go, LIMIT_INT64, LIMIT_STD};
    let ns = match parse_duration_go(s, LIMIT_STD, false, "time: ") {
        Ok(ns) => ns,
        Err(_) => parse_duration_go(s, LIMIT_INT64, true, "").map_err(|e| anyhow!("{}", e))?,
    };
    if ns < 0 {
        return Err(anyhow!("negative duration {} is not representable", format!("{:?}", s)));
    }
    Ok(Duration(std::time::Duration::new((ns / 1_000_000_000) as u64, (ns % 1_000_000_000) as u32)))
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
