use crate::metrics::cpu_stats::*;
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::info::{MemInfo, TimedAction};
use crate::metrics::cpu_stats::{AvgStat, TimesStat};
use crate::site_replication::ReplicateInfo;
use s3lite_kernel::internal::net::NetDevLine;
use std::time::SystemTime;

// Float64Histogram is the local copy of runtime/metrics.Float64Histogram (localF64H).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Float64Histogram {
    #[serde(rename = "counts", default, skip_serializing_if = "Vec::is_empty")]
    pub counts: Vec<u64>,
    #[serde(rename = "buckets", default, skip_serializing_if = "Vec::is_empty")]
    pub buckets: Vec<f64>,
}

impl Float64Histogram {
// Merge other into the histogram: the first one is taken as is, later ones are added when the buckets agree.
    pub(super) fn merge(&mut self, other: &Float64Histogram) {
        if self.buckets.is_empty() {
            *self = other.clone();
        } else if self.buckets.len() == other.buckets.len() {
            for (own, count) in self.counts.iter_mut().zip(&other.counts) {
                *own += *count;
            }
        }
    }
}
