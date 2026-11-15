//! PORT OF go-src/internal/bucket/bandwidth/measurement.go (92 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

// Copyright (c) 2015-2021 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
// (GNU AGPLv3, see original source header)

/// betaBucket is the weight used to calculate exponential moving average
pub const betaBucket: f64 = 0.1; // Number of averages considered = 1/(1-betaObject)

/// State guarded by bucketMeasurement.lock (Go keeps it as sibling fields).
#[derive(Default)]
pub struct bucketMeasurementState {
    pub startTime: Option<Instant>, // Start time for window (None == zero time.Time)
    pub expMovingAvg: f64,          // Previously calculate sliding window
}

/// bucketMeasurement captures the bandwidth details for one bucket
#[derive(Default)]
pub struct bucketMeasurement {
    pub lock: parking_lot::Mutex<bucketMeasurementState>, // guards startTime and expMovingAvg
    pub bytesSinceLastWindow: AtomicU64, // Total bytes since last window was processed
}

/// newBucketMeasurement creates a new instance of the measurement with the initial start time.
pub fn newBucketMeasurement(initTime: Instant) -> bucketMeasurement {
    bucketMeasurement {
        lock: parking_lot::Mutex::new(bucketMeasurementState { startTime: Some(initTime), expMovingAvg: 0.0 }),
        bytesSinceLastWindow: AtomicU64::new(0),
    }
}

impl bucketMeasurement {
    /// incrementBytes add bytes reported for a bucket.
    pub fn incrementBytes(&self, bytes: u64) {
        self.bytesSinceLastWindow.fetch_add(bytes, Ordering::SeqCst);
    }

    /// updateExponentialMovingAverage processes the measurements captured so far.
    pub fn updateExponentialMovingAverage(&self, endTime: Instant) {
        // Calculate aggregate avg bandwidth and exp window avg
        let mut g = self.lock.lock();
        // defer: m.startTime = endTime; m.lock.Unlock()
        let startTime = g.startTime;
        g.startTime = Some(endTime);

        let startTime = match startTime {
            None => return, // m.startTime.IsZero()
            Some(t) => t,
        };

        if endTime < startTime {
            return;
        }

        let duration = endTime.duration_since(startTime);

        let bytesSinceLastWindow = self.bytesSinceLastWindow.swap(0, Ordering::SeqCst);

        if g.expMovingAvg == 0.0 {
            // Should address initial calculation and should be fine for resuming from 0
            g.expMovingAvg = bytesSinceLastWindow as f64 / duration.as_secs_f64();
            return;
        }

        let increment = bytesSinceLastWindow as f64 / duration.as_secs_f64();
        g.expMovingAvg = exponentialMovingAverage(betaBucket, g.expMovingAvg, increment);
    }

    /// getExpMovingAvgBytesPerSecond returns the exponential moving average for the bucket in bytes
    pub fn getExpMovingAvgBytesPerSecond(&self) -> f64 {
        let g = self.lock.lock();
        g.expMovingAvg
    }
}

/// exponentialMovingAverage calculates the exponential moving average
pub fn exponentialMovingAverage(beta: f64, previousAvg: f64, incrementAvg: f64) -> f64 {
    (1.0 - beta) * incrementAvg + beta * previousAvg
}
