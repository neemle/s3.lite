use crate::metrics::null_default;
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::metrics::JobMetric;

// BatchJobMetrics contains metrics for batch operations
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct BatchJobMetrics {
    #[serde(rename = "collected", default)]
    pub collected_at: Timestamp,
    #[serde(rename = "Jobs", default, deserialize_with = "null_default")]
    pub jobs: HashMap<String, JobMetric>,
}

impl BatchJobMetrics {
// Merge other into 'o'.
    pub fn merge(&mut self, other: &BatchJobMetrics) {
        if self.collected_at < other.collected_at {
            self.collected_at = other.collected_at;
        }
        for (k, value) in &other.jobs {
            match self.jobs.get(k) {
                Some(current) if !(value.last_update >= current.last_update) => {}
                _ => {
                    self.jobs.insert(k.clone(), value.clone());
                }
            }
        }
    }
}
