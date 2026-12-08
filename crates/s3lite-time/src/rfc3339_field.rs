//! serde adapter for a Go `time.Timestamp` JSON field (`#[serde(with = "s3lite_time::rfc3339_field")]`).
//!
//! `Timestamp` already (de)serializes like Go's `json.Marshal` (RFC 3339, trailing zeros of the fraction trimmed, the
//! zero time as `0001-01-01T00:00:00Z`), so the adapter only exists for fields that name it explicitly.
use crate::Timestamp;
use serde::{Deserializer, Serializer};

pub fn serialize<S: Serializer>(timestamp: &Timestamp, serializer: S) -> Result<S::Ok, S::Error> {
    serde::Serialize::serialize(timestamp, serializer)
}

pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Timestamp, D::Error> {
    <Timestamp as serde::Deserialize>::deserialize(deserializer)
}

#[cfg(test)]
#[path = "rfc3339_field_tests.rs"]
mod rfc3339_field_tests;
