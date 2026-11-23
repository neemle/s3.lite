use std::time::Duration as StdDuration;
use serde::{Deserialize, Serialize};
use crate::perf::timings::Timings;
use crate::perf::sorted_durations::SortedDurations;

/// TimeDurations is a list of durations (Go: `type TimeDurations []time.Duration`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TimeDurations(pub Vec<StdDuration>);

impl std::ops::Deref for TimeDurations {
    type Target = Vec<StdDuration>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl std::ops::DerefMut for TimeDurations {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl From<Vec<StdDuration>> for TimeDurations {
    fn from(value: Vec<StdDuration>) -> Self {
        TimeDurations(value)
    }
}

impl Extend<StdDuration> for TimeDurations {
    fn extend<I: IntoIterator<Item = StdDuration>>(&mut self, iter: I) {
        self.0.extend(iter)
    }
}

impl Serialize for TimeDurations {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        use serde::ser::SerializeSeq;
        let mut seq = serializer.serialize_seq(Some(self.0.len()))?;
        for duration in self.0.iter() {
            seq.serialize_element(&(duration.as_nanos() as i64))?;
        }
        seq.end()
    }
}

impl<'de> Deserialize<'de> for TimeDurations {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        let value: Option<Vec<i64>> = Option::deserialize(deserializer)?;
        Ok(TimeDurations(value.unwrap_or_default().into_iter().map(|n| StdDuration::from_nanos(n.max(0) as u64)).collect()))
    }
}

impl TimeDurations {
/// Measure - calculate the latency metrics of the durations.
    pub fn measure(&self) -> Timings {
        if self.0.is_empty() {
            return Timings::default();
        }
        let sorted = SortedDurations::new(self.0.clone());
        let nanos = |duration: StdDuration| -> u64 { duration.as_nanos() as u64 }; // Go: uint64(time.Duration), i.e. nanoseconds

        let avg = sorted.average();
        let stddev = sorted.standard_deviation(avg);
        let (long_avg, short_avg) = sorted.extremes_average();
        let (min, max) = (sorted.min(), sorted.max());

        Timings {
            avg: nanos(avg),
            p50: nanos(sorted.percentile(0.50)),
            p75: nanos(sorted.percentile(0.75)),
            p95: nanos(sorted.percentile(0.95)),
            p99: nanos(sorted.percentile(0.99)),
            p999: nanos(sorted.percentile(0.999)),
            long5p: nanos(long_avg),
            short5p: nanos(short_avg),
            max: nanos(max),
            min: nanos(min),
            std_dev: nanos(stddev),
            range: nanos(max - min),
        }
    }
}
