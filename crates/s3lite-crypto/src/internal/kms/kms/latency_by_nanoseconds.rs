//! The latency histogram in JSON: the bound of a bucket is a key, so it is written as its nanoseconds in a string, the way
//! the reference encodes the keys of a `map[time.Duration]uint64`.

use std::collections::HashMap;
use std::time::Duration;

pub(super) fn serialize<S: serde::Serializer>(latency: &HashMap<Duration, u64>, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.collect_map(latency.iter().map(|(bound, count)| (bound.as_nanos().to_string(), count)))
}

pub(super) fn deserialize<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<HashMap<Duration, u64>, D::Error> {
    let by_name: HashMap<String, u64> = serde::Deserialize::deserialize(deserializer)?;
    by_name.into_iter().map(|(nanoseconds, count)| nanoseconds.parse::<u64>().map(|nanoseconds| (Duration::from_nanos(nanoseconds), count)).map_err(serde::de::Error::custom)).collect()
}

#[cfg(test)]
#[path = "latency_by_nanoseconds_tests.rs"]
mod latency_by_nanoseconds_tests;
