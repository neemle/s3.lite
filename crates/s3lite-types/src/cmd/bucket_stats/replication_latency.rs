use s3lite_time::Timestamp;
use crate::domain::types::last_minute::{LastMinuteHistogram, size_tag_to_string};
use crate::reloc::replication::{
    ActiveWorkerStat, InQueueMetric, MIN_LARGE_OBJ_SIZE, RTimedMetrics, ReplicationLastHour,
    ReplicationLastMinute, ReplicationMRFStats, XferStats,
};
use s3lite_admin_types::ProxyMetric;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::Duration;
use crate::admin_types;

// go:generate msgp -file $GOFILE

/// ReplicationLatency holds information of bucket operations latency, such us uploads
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct ReplicationLatency {
    // Single & Multipart PUTs latency
    #[serde(rename = "UploadHistogram")]
    pub upload_histogram: LastMinuteHistogram,
}

impl ReplicationLatency {
/// Merge two replication latency into a new one
    pub fn merge(&self, other: &ReplicationLatency) -> ReplicationLatency {
        let mut new_repl_latency = ReplicationLatency::default();
        new_repl_latency.upload_histogram = self.upload_histogram.merge(other.upload_histogram);
        new_repl_latency
    }

/// Get upload latency of each object size range
    pub fn get_upload_latency(&self) -> HashMap<String, u64> {
        let mut ret: HashMap<String, u64> = HashMap::new();
        let mut hist = self.upload_histogram; // value receiver in Go: work on a copy
        let avg = hist.get_avg_data();
        for (k, value) in avg.iter().enumerate() {
            // Convert nanoseconds to milliseconds
            ret.insert(size_tag_to_string(k), value.avg().as_millis() as u64);
        }
        ret
    }

/// Update replication upload latency with a new value
    pub fn update(&mut self, size: i64, duration: Duration) {
        self.upload_histogram.add_entry(size, duration);
    }
}
