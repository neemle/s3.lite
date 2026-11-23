use crate::metrics::sorted;
use crate::metrics::cpu_stats::*;
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::info::{MemInfo, TimedAction};
use crate::metrics::cpu_stats::{AvgStat, TimesStat};
use crate::site_replication::ReplicateInfo;
use s3lite_kernel::internal::net::NetDevLine;
use std::time::SystemTime;
use crate::metrics::float64_histogram::Float64Histogram;

// RuntimeMetrics contains metrics for the go runtime (runtime/metrics); histograms are {counts, buckets} objects.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RuntimeMetrics {
    // UintMetrics contains KindUint64 values
    #[serde(rename = "uintMetrics", default, skip_serializing_if = "HashMap::is_empty", serialize_with = "sorted")]
    pub uint_metrics: HashMap<String, u64>,
    // FloatMetrics contains KindFloat64 values
    #[serde(rename = "floatMetrics", default, skip_serializing_if = "HashMap::is_empty", serialize_with = "sorted")]
    pub float_metrics: HashMap<String, f64>,
    // HistMetrics contains KindFloat64Histogram values
    #[serde(rename = "histMetrics", default, skip_serializing_if = "HashMap::is_empty", serialize_with = "sorted")]
    pub hist_metrics: HashMap<String, Float64Histogram>,
    // N tracks the number of merged entries.
    #[serde(rename = "n", default)]
    pub n: i32,
}

impl RuntimeMetrics {
// Merge other into 'm'.
    pub fn merge(&mut self, other: &RuntimeMetrics) {
        for (k, value) in &other.uint_metrics {
            *self.uint_metrics.entry(k.clone()).or_insert(0) += *value;
        }
        for (k, value) in &other.float_metrics {
            *self.float_metrics.entry(k.clone()).or_insert(0.0) += *value;
        }
        for (k, value) in &other.hist_metrics {
            self.hist_metrics.entry(k.clone()).or_default().merge(value);
        }
        self.n += other.n;
    }
}
