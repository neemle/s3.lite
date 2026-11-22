//! Items lowered out of `cmd/metrics_resource/part_01_resource_metrics_collection_interval` so that the crates form a DAG (services split, phase A).

use std::collections::HashMap;
use crate::cmd::MetricName;
use std::borrow::Cow;

pub(crate) const CPU_IO_WAIT: MetricName = Cow::Borrowed("iowait");

pub const CPU_IDLE: MetricName = Cow::Borrowed("idle");

pub(crate) fn get_resource_key(name: &MetricName, labels: &HashMap<String, String>) -> String {
    // labels are used to uniquely identify a metric
    // e.g. reads_per_sec_{drive} inside the map
    let sfx = labels.values().map(String::as_str).collect::<Vec<_>>().join("_");

    name.to_string() + "_" + &sfx
}
