use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use crate::info::MemInfo;

// MemMetrics contains metrics for memory.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MemMetrics {
    // Time these metrics were collected
    #[serde(rename = "collected", default)]
    pub collected_at: Timestamp,

    #[serde(rename = "memInfo", default)]
    pub info: MemInfo,
}

impl MemMetrics {
// Merge other into 'm'.
    pub fn merge(&mut self, other: &MemMetrics) {
        if self.collected_at < other.collected_at {
            self.collected_at = other.collected_at;
        }
        self.info.total = self.info.total.wrapping_add(other.info.total);
        self.info.used = self.info.used.wrapping_add(other.info.used);
        self.info.free = self.info.free.wrapping_add(other.info.free);
        self.info.available = self.info.available.wrapping_add(other.info.available);
        self.info.shared = self.info.shared.wrapping_add(other.info.shared);
        self.info.cache = self.info.cache.wrapping_add(other.info.cache);
        self.info.buffers = self.info.buffers.wrapping_add(other.info.buffers);
    }
}
