//! serde adapter for a `time.Duration` JSON field (`#[serde(with = "s3lite_time::nanos_duration")]`).
//!
//! The reference marshals a time.Duration as an integer count of nanoseconds (the pre-KV config.json of old releases
//! holds the Kafka batch commit timeout and the MQTT reconnect / keep alive intervals this way). std's Duration is a
//! {secs, nanos} struct for serde, which cannot read what the reference wrote. This reads the reference form (and, for
//! files this port wrote earlier, the struct form) and writes the reference form. Negative the reference durations clamp
//! to zero (std durations are unsigned).
use serde::{Deserialize, Deserializer, Serializer};
use std::time::Duration;

#[derive(Deserialize)]
#[serde(untagged)]
enum Repr {
    Nanos(i64),
    Native { secs: u64, nanos: u32 },
}

pub fn serialize<S: Serializer>(duration: &Duration, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_i64(duration.as_nanos().min(i64::MAX as u128) as i64)
}

pub fn deserialize<'de, D: Deserializer<'de>>(de: D) -> Result<Duration, D::Error> {
    Ok(match Repr::deserialize(de)? {
        Repr::Nanos(n) => Duration::from_nanos(n.max(0) as u64),
        Repr::Native { secs, nanos } => Duration::new(secs, nanos),
    })
}

#[cfg(test)]
#[path = "nanos_duration_tests.rs"]
mod nanos_duration_tests;
