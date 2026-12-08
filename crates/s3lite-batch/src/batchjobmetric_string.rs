#![warn(unused_must_use)]
use super::*;

// fn _() {
// 	// An "invalid array index" compiler error signifies that the constant values have changed.
// 	// Re-run the stringer command to generate them again.
// 	var x [1]struct{}
// 	_ = x[batchJobMetricReplication-0]
// 	_ = x[batchJobMetricKeyRotation-1]
// 	_ = x[batchJobMetricExpire-2]
// }

pub(crate) const _BATCH_JOB_METRIC_NAME: &str = "ReplicationKeyRotationExpire";

pub(crate) static _BATCH_JOB_METRIC_INDEX: [u8; 4] = [0, 11, 22, 28];

impl BatchJobMetric {
    pub fn string(&self) -> String {
        let i = self.0;
        let index = (i - 0) as i64;
        if index as usize >= _BATCH_JOB_METRIC_INDEX.len() - 1 {
            return format!("batchJobMetric({i})");
        }
        _BATCH_JOB_METRIC_NAME[_BATCH_JOB_METRIC_INDEX[index as usize] as usize.._BATCH_JOB_METRIC_INDEX[index as usize + 1] as usize].to_string()
    }
}
#[cfg(test)]
#[path = "batchjobmetric_string_tests.rs"]
mod batchjobmetric_string_tests;
