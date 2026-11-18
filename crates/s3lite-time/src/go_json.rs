//! serde adapter for a Go `time.Timestamp` JSON field (`#[serde(with = "s3lite_time::go_json")]`).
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
mod tests {
    use super::*;
    use chrono::{TimeZone, Utc};

    #[derive(serde::Serialize, serde::Deserialize, Default, PartialEq, Debug)]
    struct Wrapper {
        #[serde(with = "super", rename = "t")]
        timestamp: Timestamp,
    }

    #[test]
    fn unset_time_is_go_zero_in_json() {
        let w = Wrapper::default();
        assert_eq!(serde_json::to_string(&w).unwrap(), r#"{"t":"0001-01-01T00:00:00Z"}"#);
        let back: Wrapper = serde_json::from_str(r#"{"t":"0001-01-01T00:00:00Z"}"#).unwrap();
        assert_eq!(back, Wrapper::default());
    }

    #[test]
    fn real_times_use_go_spelling() {
        let w = Wrapper { timestamp: Timestamp(Utc.timestamp_opt(1_700_000_000, 120_000_000).unwrap()) };
        assert_eq!(serde_json::to_string(&w).unwrap(), r#"{"t":"2023-11-14T22:13:20.12Z"}"#);
        let w = Wrapper { timestamp: Timestamp(Utc.timestamp_opt(1_700_000_000, 0).unwrap()) };
        assert_eq!(serde_json::to_string(&w).unwrap(), r#"{"t":"2023-11-14T22:13:20Z"}"#);
        let w = Wrapper { timestamp: Timestamp::epoch() };
        assert_eq!(serde_json::to_string(&w).unwrap(), r#"{"t":"1970-01-01T00:00:00Z"}"#);
    }
}
