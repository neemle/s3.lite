use serde::{Deserialize, Serialize};

#[cfg(test)]
#[path = "float64_histogram_regression_tests.rs"]
mod regression_tests;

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
        } else if self.buckets == other.buckets {
            for (own, count) in self.counts.iter_mut().zip(&other.counts) {
                *own += *count;
            }
        }
    }
}
