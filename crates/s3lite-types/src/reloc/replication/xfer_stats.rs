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
use crate::reloc::replication::constants::XFER_RATE_WINDOW;
use crate::reloc::replication::target_replication::{calc_avg, new_rate_measurement, new_sma};
use crate::reloc::replication::rate_measurement::RateMeasurement;
use crate::reloc::replication::sma::SMA;

// XferStats has transfer stats for replication
#[derive(Default, Serialize, Deserialize)]
pub struct XferStats {
    #[serde(rename = "currRate", alias = "cr")]
    pub curr: f64,
    #[serde(rename = "avgRate", alias = "av")]
    pub avg: f64,
    #[serde(rename = "peakRate", alias = "p")]
    pub peak: f64,
    #[serde(rename = "n")]
    pub n: i64,
    #[serde(skip)]
    pub measure: Option<Arc<RateMeasurement>>,
    #[serde(skip)]
    pub sma: Option<SMA>,
}

impl Clone for XferStats {
    fn clone(&self) -> XferStats {
        XferStats::duplicate(self)
    }
}

impl XferStats {
// Clone returns a copy of XferStats
    pub fn duplicate(&self) -> XferStats {
        let receiver = self;
        let curr = receiver.curr();
        let mut peak = receiver.peak;
        if curr > peak {
            peak = curr;
        }
        XferStats {
            curr: curr,
            avg: receiver.avg,
            peak: peak,
            n: receiver.n,
            measure: receiver.measure.clone(),
            sma: None,
        }
    }
}

impl XferStats {
pub fn string(&self) -> String {
        let receiver = self;
        format!("curr={:.6} avg={:.6}, peak={:.6}", receiver.curr(), receiver.avg, receiver.peak)
    }

pub fn curr(&self) -> f64 {
        self.measure.as_ref().map_or(0.0, |measure| measure.get_exp_moving_avg_bytes_per_second())
    }

pub fn merge(&self, other: &XferStats) -> XferStats {
        let receiver = self;
        let curr = calc_avg(receiver.curr(), other.curr(), receiver.n, other.n);
        let mut peak = receiver.peak;
        if other.peak > peak {
            peak = other.peak;
        }
        if curr > peak {
            peak = curr;
        }
        XferStats {
            avg: calc_avg(receiver.avg, other.avg, receiver.n, other.n),
            peak: peak,
            curr: curr,
            measure: receiver.measure.clone(),
            n: receiver.n + other.n,
            sma: None,
        }
    }
}

impl std::fmt::Display for XferStats {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.string())
    }
}

impl XferStats {
// Add a new transfer
    pub fn add_size(&mut self, size: i64, _t: Duration) {
        let receiver = self;
        // Statistics that came from a peer or from a merge have neither: they start here.
        let measure = receiver.measure.get_or_insert_with(|| new_rate_measurement(Timestamp::now()));
        measure.increment_bytes(size as u64);
        receiver.curr = measure.get_exp_moving_avg_bytes_per_second();
        let sma = receiver.sma.get_or_insert_with(|| new_sma(XFER_RATE_WINDOW));
        sma.add_sample(receiver.curr);
        receiver.avg = sma.simple_moving_avg();
        if receiver.curr > receiver.peak {
            receiver.peak = receiver.curr;
        }
        receiver.n += 1;
    }
}
