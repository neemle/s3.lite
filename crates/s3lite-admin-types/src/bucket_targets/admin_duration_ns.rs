//! serde adapter for Go `time.Duration` (int64 nanoseconds) held as std `Duration`.

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::time::Duration;

pub fn serialize<S: Serializer>(value: &Duration, serializer: S) -> std::result::Result<S::Ok, S::Error> {
    (value.as_nanos() as i64).serialize(serializer)
}

pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Duration, D::Error> {
    let n = i64::deserialize(deserializer)?;
    Ok(Duration::from_nanos(if n < 0 { 0 } else { n as u64 }))
}

pub fn is_zero(value: &Duration) -> bool {
    value.is_zero()
}
