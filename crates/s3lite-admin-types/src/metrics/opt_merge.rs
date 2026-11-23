use crate::metrics::cpu_stats::*;
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::info::{MemInfo, TimedAction};
use crate::metrics::cpu_stats::{AvgStat, TimesStat};
use crate::site_replication::ReplicateInfo;
use s3lite_kernel::internal::net::NetDevLine;
use std::time::SystemTime;

pub(crate) fn is_zero_i32(value: &i32) -> bool {
    *value == 0
}

// encoding/json writes map keys sorted: every map of the metrics types goes through this.
pub(super) fn sorted<S, K, V>(map: &HashMap<K, V>, serializer: S) -> std::result::Result<S::Ok, S::Error>
where
    S: serde::Serializer,
    K: Serialize + Ord,
    V: Serialize,
{
    serializer.collect_map(map.iter().collect::<std::collections::BTreeMap<_, _>>())
}

// Option<map>: nil is written as null (callers skip it), a present map is written sorted.
pub(super) fn sorted_opt<S, K, V>(map: &Option<HashMap<K, V>>, serializer: S) -> std::result::Result<S::Ok, S::Error>
where
    S: serde::Serializer,
    K: Serialize + Ord,
    V: Serialize,
{
    match map {
        Some(map) => sorted(map, serializer),
        None => serializer.serialize_none(),
    }
}

// Go writes a nil slice / map as `null` and reads `null` as nil: such a member decodes to the empty value.
pub(super) fn null_default<'de, D, T>(deserializer: D) -> std::result::Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Default + serde::Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

// A Go slice that was never filled is nil, which encoding/json writes as `null` (not `[]`).
pub(crate) fn nil_if_empty<S, T>(value: &Vec<T>, serializer: S) -> std::result::Result<S::Ok, S::Error>
where
    S: serde::Serializer,
    T: Serialize,
{
    if value.is_empty() {
        serializer.serialize_none()
    } else {
        value.serialize(serializer)
    }
}

// merge_opt merges `other` into `dst`, cloning when dst is empty.
// Go: `if r.X == nil && other.X != nil { r.X = &X{} }; r.X.Merge(other.X)` -- merge into a fresh value, so that what the
// type's Merge does not carry over (the interface names of NetMetrics) stays empty in the aggregate.
pub(super) fn merge_opt_new<T: Default>(destination: &mut Option<T>, other: &Option<T>, merge: impl Fn(&mut T, &T)) {
    if let Some(source) = other {
        merge(destination.get_or_insert_with(T::default), source);
    }
}

pub(super) fn merge_opt<T: Clone>(destination: &mut Option<T>, other: &Option<T>, merge: impl Fn(&mut T, &T)) {
    match (destination.as_mut(), other) {
        (_, None) => {}
        (None, Some(other)) => *destination = Some(other.clone()),
        (Some(destination), Some(other)) => merge(destination, other),
    }
}

// TimedAction lives in info.rs; this adds the accumulate helper used by Merge.
pub(super) fn merge_timed(destination: &mut TimedAction, other: &TimedAction) {
    destination.count += other.count;
    destination.acc_time += other.acc_time;
    if other.min_time != 0 && (destination.min_time == 0 || other.min_time < destination.min_time) {
        destination.min_time = other.min_time;
    }
    if other.max_time > destination.max_time {
        destination.max_time = other.max_time;
    }
    destination.bytes += other.bytes;
}

pub(super) fn merge_u64_map(destination: &mut HashMap<String, u64>, other: &HashMap<String, u64>) {
    for (k, value) in other {
        *destination.entry(k.clone()).or_insert(0) += *value;
    }
}

pub(super) fn merge_timed_map(destination: &mut HashMap<String, TimedAction>, other: &HashMap<String, TimedAction>) {
    for (k, value) in other {
        merge_timed(destination.entry(k.clone()).or_default(), value);
    }
}

// Go omitempty on a map: nil and empty are both left out.
pub(super) fn opt_map_is_empty<V>(map: &Option<HashMap<String, V>>) -> bool {
    map.as_ref().is_none_or(std::collections::HashMap::is_empty)
}

// Go zero time.Time (0001-01-01T00:00:00Z): what a never filled `time.Time` member of RPCMetrics holds and writes.
pub(super) fn go_zero_time() -> SystemTime {
    SystemTime::from(Timestamp::zero())
}
