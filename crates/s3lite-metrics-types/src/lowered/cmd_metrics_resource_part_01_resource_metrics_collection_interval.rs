//! Items lowered out of `cmd/metrics_resource/part_01_resource_metrics_collection_interval` so that the crates form a DAG (services split, phase A).

use std::collections::HashMap;
use s3lite_service_core::cmd::MetricName;
use s3lite_ctx::Ctx;
use std::borrow::Cow;
use s3lite_admin_types;

pub const CPU_IO_WAIT: MetricName = Cow::Borrowed("iowait");

pub const CPU_IDLE: MetricName = Cow::Borrowed("idle");

pub fn get_resource_key(name: &MetricName, labels: &HashMap<String, String>) -> String {
    // labels are used to uniquely identify a metric
    // e.g. reads_per_sec_{drive} inside the map
    let sfx = labels.values().map(String::as_str).collect::<Vec<_>>().join("_");

    name.to_string() + "_" + &sfx
}
