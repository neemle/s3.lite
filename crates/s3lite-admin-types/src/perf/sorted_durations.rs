use std::time::Duration as StdDuration;
use serde::{Deserialize, Serialize};

/// Durations in ascending order, never empty: the order is what the percentiles and the extremes read.
pub(super) struct SortedDurations(pub(super) Vec<StdDuration>);

impl SortedDurations {
pub(super) fn new(mut durations: Vec<StdDuration>) -> Self {
        assert!(!durations.is_empty(), "the statistics of no durations are undefined");
        durations.sort();
        SortedDurations(durations)
    }

pub(super) fn min(&self) -> StdDuration {
        self.0[0]
    }

pub(super) fn max(&self) -> StdDuration {
        self.0[self.0.len() - 1]
    }

pub(super) fn average(&self) -> StdDuration {
        let total: StdDuration = self.0.iter().sum();
        total / (self.0.len() as u32)
    }

// The duration at the rank `percentile` (0.0 to 1.0) of the sorted durations.
    pub(super) fn percentile(&self, percentile: f64) -> StdDuration {
        self.0[((percentile * self.0.len() as f64) as usize).min(self.0.len() - 1)]
    }

// standardDeviation of the durations around their average.
    pub(super) fn standard_deviation(&self, avg: StdDuration) -> StdDuration {
        let avg_f = avg.as_secs_f64();
        let mut sq = 0f64;
        for duration in self.0.iter() {
            let diff = duration.as_secs_f64() - avg_f;
            sq += diff * diff;
        }
        StdDuration::from_secs_f64((sq / self.0.len() as f64).sqrt())
    }

// extremesAverage is the average of the longest and of the shortest 5% of the sorted durations (at least one each).
    pub(super) fn extremes_average(&self) -> (StdDuration, StdDuration) {
        let n = self.0.len();
        let count = (n / 20).max(1);
        let long_sum: StdDuration = self.0[n - count..].iter().sum();
        let short_sum: StdDuration = self.0[..count].iter().sum();
        (long_sum / (count as u32), short_sum / (count as u32))
    }
}
