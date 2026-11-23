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

// SMA struct for calculating simple moving average
#[derive(Default, Clone)]
pub struct SMA {
    pub buf: Vec<f64>,
    pub window: usize, // len of buf
    pub idx: usize, // current index in buf
    pub c_avg: f64, // cumulative average
    pub prev_sma: f64,
    pub filled_buf: bool,
}

impl SMA {
pub(crate) fn add_sample(&mut self, next: f64) {
        let sma = self;
        let previous = sma.buf[sma.idx];
        sma.buf[sma.idx] = next;

        if sma.filled_buf {
            sma.prev_sma += (next - previous) / sma.window as f64;
            sma.c_avg += (next - sma.c_avg) / sma.window as f64;
        } else {
            sma.c_avg = sma.simple_moving_avg();
            sma.prev_sma = sma.c_avg;
        }
        if sma.idx == sma.window - 1 {
            sma.filled_buf = true;
        }
        sma.idx = (sma.idx + 1) % sma.window;
    }

pub(crate) fn simple_moving_avg(&self) -> f64 {
        let sma = self;
        if sma.filled_buf {
            return sma.prev_sma;
        }
        let mut tot: f64 = 0.0;
        for value in sma.buf.iter() {
            tot += *value;
        }
        tot / (sma.idx + 1) as f64
    }
}
