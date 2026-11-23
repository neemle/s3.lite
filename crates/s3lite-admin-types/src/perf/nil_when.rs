use std::time::Duration as StdDuration;
use serde::{Deserialize, Serialize};
use crate::perf::speed_test_stat_server::SpeedTestStatServer;

/// Go appends to a nil slice: before the first server result `servers` is `null`, never `[]`.
pub(super) fn nil_when_empty<S: serde::Serializer>(value: &[SpeedTestStatServer], serializer: S) -> std::result::Result<S::Ok, S::Error> {
    if value.is_empty() {
        return serializer.serialize_none();
    }
    serializer.collect_seq(value)
}

pub(super) fn empty_when_nil<'de, D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Vec<SpeedTestStatServer>, D::Error> {
    Ok(Option::<Vec<SpeedTestStatServer>>::deserialize(deserializer)?.unwrap_or_default())
}
