use crate::reloc::replication::timed::*;
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, LazyLock};
use std::time::Duration;
use std::sync::atomic::{AtomicU64, Ordering};
use parking_lot::Mutex;
use regex::Regex;
use s3lite_kernel::domain::kernel::units;
use s3lite_bucket_rules::domain::bucket_rules::replication;
use crate::reloc::reserved::RESERVED_METADATA_PREFIX_LOWER;
use crate::reloc::replication::constants::BETA;
use crate::reloc::replication::target_replication::exponential_moving_average;
use crate::reloc::replication::rate_measurement_data::RateMeasurementData;

pub struct RateMeasurement {
    pub lock: Mutex<RateMeasurementData>,
    pub bytes_since_last_window: AtomicU64, // Total bytes since last window was processed
}

impl RateMeasurement {
// incrementBytes add bytes reported for a bucket/target.
    pub fn increment_bytes(&self, bytes: u64) {
        self.bytes_since_last_window.fetch_add(bytes, Ordering::SeqCst);
    }

// updateExponentialMovingAverage processes the measurements captured so far.
    pub fn update_exponential_moving_average(&self, end_time: Timestamp) {
        // Calculate aggregate avg bandwidth and exp window avg
        let mut state = self.lock.lock();
        // defer: m.startTime = endTime; m.lock.Unlock()
        let _r: () = (|| {
            if state.start_time.is_zero() {
                return;
            }

            if end_time < state.start_time {
                return;
            }

            let elapsed = end_time - state.start_time;
            let duration = elapsed.num_nanoseconds().unwrap_or(i64::MAX) as f64 / 1e9;

            let bytes_since_last_window = self.bytes_since_last_window.swap(0, Ordering::SeqCst);

            if state.exp_moving_avg == 0.0 {
                // Should address initial calculation and should be fine for resuming from 0
                state.exp_moving_avg = bytes_since_last_window as f64 / duration;
                return;
            }

            let increment = bytes_since_last_window as f64 / duration;
            state.exp_moving_avg = exponential_moving_average(BETA, state.exp_moving_avg, increment);
        })();
        state.start_time = end_time;
    }

// getExpMovingAvgBytesPerSecond returns the exponential moving average for the bucket/target in bytes
    pub fn get_exp_moving_avg_bytes_per_second(&self) -> f64 {
        let state = self.lock.lock();
        state.exp_moving_avg
    }
}
