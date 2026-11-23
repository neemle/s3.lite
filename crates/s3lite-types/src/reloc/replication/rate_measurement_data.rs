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

// Number of averages considered = 1/(1-beta)

// rateMeasurementData is the part of rateMeasurement guarded by `lock`.
// TODO(port): Go keeps these fields next to the mutex; Rust folds them into the lock.
pub struct RateMeasurementData {
    pub start_time: Timestamp, // Start time for window
    pub exp_moving_avg: f64, // Previously calculated exponential moving average
}
