//! pkg shim `xtime` (owner: G5) -- pkg/xtime
//! Duration with day ("d") and week ("w") units, used by batch job YAML.
#![warn(unused_must_use)]
use crate::prelude::*;
use std::fmt;

/// Duration is a wrapper around time.Duration that supports YAML/JSON (un)marshalling
/// with extended units.
#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Duration(pub std::time::Duration);

impl fmt::Debug for Duration {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.string())
    }
}
impl fmt::Display for Duration {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.string())
    }
}

impl From<std::time::Duration> for Duration {
    fn from(duration: std::time::Duration) -> Self {
        Duration(duration)
    }
}
impl From<Duration> for std::time::Duration {
    fn from(duration: Duration) -> Self {
        duration.0
    }
}

impl Duration {
    /// Returns the std Duration value.
    pub fn std_duration(&self) -> std::time::Duration {
        self.0
    }

    pub fn string(&self) -> String {
        s3lite_time::duration_string(self.0)
    }

    pub fn is_zero(&self) -> bool {
        self.0.is_zero()
    }

    pub fn marshal_json(&self) -> Result<Vec<u8>> {
        Ok(serde_json::to_vec(&self.string()).unwrap_or_default())
    }

    pub fn unmarshal_json(&mut self, data: &[u8]) -> Result<()> {
        let value: serde_json::Value = serde_json::from_slice(data)?;
        *self = match value {
            serde_json::Value::String(text) if text.is_empty() => *self,
            serde_json::Value::String(text) => parse_duration(&text)?,
            serde_json::Value::Number(n) => Duration(std::time::Duration::from_nanos(n.as_u64().unwrap_or(0))),
            _ => return Err(anyhow!("invalid duration")),
        };
        Ok(())
    }
}

/// ParseDuration parses a duration string like pkg xtime: the std `time.ParseDuration` first and, when that
/// fails, the same grammar with the additional units "d" (24h) and "w" (7d) (there is no "y" unit). The error is the one
/// of the second parser (no "time: " prefix). std durations are unsigned, a negative result is an error.
pub fn parse_duration(text: &str) -> Result<Duration> {
    use s3lite_time::go_syntax::{parse_duration_go, LIMIT_INT64, LIMIT_STD};
    let ns = match parse_duration_go(text, LIMIT_STD, false, "time: ") {
        Ok(ns) => ns,
        Err(_) => parse_duration_go(text, LIMIT_INT64, true, "").map_err(|error| anyhow!("{}", error))?,
    };
    if ns < 0 {
        return Err(anyhow!("negative duration {} is not representable", format!("{:?}", text)));
    }
    Ok(Duration(std::time::Duration::new((ns / 1_000_000_000) as u64, (ns % 1_000_000_000) as u32)))
}

impl serde::Serialize for Duration {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.string())
    }
}

impl<'de> serde::Deserialize<'de> for Duration {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Raw {
            Text(String),
            Nanoseconds(u64),
        }
        match Raw::deserialize(deserializer)? {
            Raw::Text(text) => parse_duration(&text).map_err(serde::de::Error::custom),
            Raw::Nanoseconds(nanoseconds) => Ok(Duration(std::time::Duration::from_nanos(nanoseconds))),
        }
    }
}
