//! Go time.Duration as integer nanoseconds.

use serde::Deserialize;
use std::time::Duration as StdDuration;
pub fn serialize<S: serde::Serializer>(value: &StdDuration, serializer: S) -> std::result::Result<S::Ok, S::Error> {
    serializer.serialize_i64(value.as_nanos() as i64)
}
pub fn deserialize<'de, D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<StdDuration, D::Error> {
    let n = i64::deserialize(deserializer)?;
    Ok(StdDuration::from_nanos(n.max(0) as u64))
}
