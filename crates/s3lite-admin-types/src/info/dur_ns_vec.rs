//! Go []time.Duration as integer nanoseconds.

use serde::Deserialize;
use std::time::Duration as StdDuration;
pub fn serialize<S: serde::Serializer>(value: &Vec<StdDuration>, serializer: S) -> std::result::Result<S::Ok, S::Error> {
    serializer.collect_seq(value.iter().map(|duration| duration.as_nanos() as i64))
}
pub fn deserialize<'de, D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Vec<StdDuration>, D::Error> {
    let value: Vec<i64> = Vec::deserialize(deserializer)?;
    Ok(value.into_iter().map(|n| StdDuration::from_nanos(n.max(0) as u64)).collect())
}
