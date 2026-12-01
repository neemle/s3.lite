//! PORT OF go-src/internal/bucket/bandwidth/measurement.go (92 lines)
#![warn(unused_must_use)]
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

// Copyright (c) 2015-2021 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
// (GNU AGPLv3, see original source header)

/// betaBucket is the weight used to calculate exponential moving average
pub const BETA_BUCKET: f64 = 0.1; // Number of averages considered = 1/(1-betaObject)

/// State guarded by bucketMeasurement.lock (Go keeps it as sibling fields).
#[derive(Default)]
pub(crate) struct BucketMeasurementState {
    pub start_time: Option<Instant>, // Start time for window (None == zero time.Time)
    pub exp_moving_avg: f64,          // Previously calculate sliding window
}

/// bucketMeasurement captures the bandwidth details for one bucket
#[derive(Default)]
pub struct BucketMeasurement {
    pub(crate) lock: parking_lot::Mutex<BucketMeasurementState>, // guards startTime and expMovingAvg
    pub bytes_since_last_window: AtomicU64, // Total bytes since last window was processed
}

/// newBucketMeasurement creates a new instance of the measurement with the initial start time.
pub fn new_bucket_measurement(init_time: Instant) -> BucketMeasurement {
    BucketMeasurement {
        lock: parking_lot::Mutex::new(BucketMeasurementState { start_time: Some(init_time), exp_moving_avg: 0.0 }),
        bytes_since_last_window: AtomicU64::new(0),
    }
}

impl BucketMeasurement {
    /// incrementBytes add bytes reported for a bucket.
    pub fn increment_bytes(&self, bytes: u64) {
        self.bytes_since_last_window.fetch_add(bytes, Ordering::SeqCst);
    }

    /// updateExponentialMovingAverage processes the measurements captured so far.
    pub fn update_exponential_moving_average(&self, end_time: Instant) {
        // Calculate aggregate avg bandwidth and exp window avg
        let mut guard = self.lock.lock();
        let Some(start_time) = guard.start_time else {
            guard.start_time = Some(end_time);
            return;
        };
        if end_time <= start_time {
            return;
        }
        guard.start_time = Some(end_time);

        let duration = end_time.duration_since(start_time);

        let bytes_since_last_window = self.bytes_since_last_window.swap(0, Ordering::SeqCst);

        if guard.exp_moving_avg == 0.0 {
            // Should address initial calculation and should be fine for resuming from 0
            guard.exp_moving_avg = bytes_since_last_window as f64 / duration.as_secs_f64();
            return;
        }

        let increment = bytes_since_last_window as f64 / duration.as_secs_f64();
        guard.exp_moving_avg = exponential_moving_average(BETA_BUCKET, guard.exp_moving_avg, increment);
    }

    /// getExpMovingAvgBytesPerSecond returns the exponential moving average for the bucket in bytes
    pub fn get_exp_moving_avg_bytes_per_second(&self) -> f64 {
        let guard = self.lock.lock();
        guard.exp_moving_avg
    }
}

/// exponentialMovingAverage calculates the exponential moving average
pub fn exponential_moving_average(beta: f64, previous_avg: f64, increment_avg: f64) -> f64 {
    (1.0 - beta) * increment_avg + beta * previous_avg
}

#[cfg(test)]
#[path = "measurement_regression_tests.rs"]
mod regression_tests;
