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
use crate::reloc::replication::constants::{DEFAULT_WINDOW_SIZE, REPLICATION_RESET, REPL_STATUS_REGEX, XFER_RATE_WINDOW};
use crate::reloc::replication::replicate_target_decision::ReplicateTargetDecision;
use crate::reloc::replication::version_purge_status_type::VersionPurgeStatusType;
use crate::reloc::replication::rate_measurement_data::RateMeasurementData;
use crate::reloc::replication::rate_measurement::RateMeasurement;
use crate::reloc::replication::xfer_stats::XferStats;
use crate::reloc::replication::sma::SMA;

/// matches k1 with all keys, returns 'true' if one of them matches
pub fn equals(k1: &str, keys: &[&str]) -> bool {
    for k2 in keys.iter() {
        if k1.eq_ignore_ascii_case(k2) {
            return true;
        }
    }
    false
}

pub fn new_replicate_target_decision(arn: &str, replicate: bool, sync: bool) -> ReplicateTargetDecision {
    
    ReplicateTargetDecision {
        replicate: replicate,
        synchronous: sync,
        arn: arn.to_string(),
        ..Default::default()
    }
}

/// constructs a replication status map from string representation
pub fn replication_statuses_map(text: &str) -> HashMap<String, replication::StatusType> {
    let mut targets: HashMap<String, replication::StatusType> = HashMap::new();
    for rep_stat_match in REPL_STATUS_REGEX.captures_iter(text) {
        let status = replication::StatusType(rep_stat_match[2].to_string());
        targets.insert(rep_stat_match[1].to_string(), status);
    }
    targets
}

/// constructs a version purge status map from string representation
pub fn version_purge_statuses_map(text: &str) -> HashMap<String, VersionPurgeStatusType> {
    let mut targets: HashMap<String, VersionPurgeStatusType> = HashMap::new();
    for purge_status_match in REPL_STATUS_REGEX.captures_iter(text) {
        targets.insert(purge_status_match[1].to_string(), replication::VersionPurgeStatusType(purge_status_match[2].to_string()));
    }
    targets
}

/// return the overall replication status for all the targets
pub fn get_composite_replication_status(map: &HashMap<String, replication::StatusType>) -> replication::StatusType {
    if map.len() == 0 {
        return replication::StatusType(String::new());
    }
    let mut completed = 0;
    for value in map.values() {
        if *value == *replication::FAILED {
            return replication::FAILED.clone();
        } else if *value == *replication::COMPLETED {
            completed += 1;
        }
    }
    if completed == map.len() {
        return replication::COMPLETED.clone();
    }
    replication::PENDING.clone()
}

/// return the overall version purge status for all the targets
pub fn get_composite_version_purge_status(map: &HashMap<String, VersionPurgeStatusType>) -> VersionPurgeStatusType {
    if map.len() == 0 {
        return replication::VersionPurgeStatusType(String::new());
    }
    let mut completed = 0;
    for value in map.values() {
        if *value == *replication::VERSION_PURGE_FAILED {
            return replication::VERSION_PURGE_FAILED.clone();
        } else if *value == *replication::VERSION_PURGE_COMPLETE {
            completed += 1;
        }
    }
    if completed == map.len() {
        return replication::VERSION_PURGE_COMPLETE.clone();
    }
    replication::VERSION_PURGE_PENDING.clone()
}

// newRateMeasurement creates a new instance of the measurement with the initial start time.
pub fn new_rate_measurement(init_time: Timestamp) -> Arc<RateMeasurement> {
    Arc::new(RateMeasurement {
        lock: Mutex::new(RateMeasurementData { start_time: init_time, exp_moving_avg: 0.0 }),
        bytes_since_last_window: AtomicU64::new(0),
    })
}

// exponentialMovingAverage calculates the exponential moving average
pub fn exponential_moving_average(beta_: f64, previous_avg: f64, increment_avg: f64) -> f64 {
    (1.0 - beta_) * increment_avg + beta_ * previous_avg
}

/// Go marshals an integral float64 as `12`, not `12.0`.
fn ser_go_float<S: serde::Serializer>(value: &f64, serializer: S) -> std::result::Result<S::Ok, S::Error> {
    if value.fract() == 0.0 && value.abs() < 1e15 { serializer.serialize_i64(*value as i64) } else { serializer.serialize_f64(*value) }
}

pub fn new_xfer_stats() -> XferStats {
    XferStats {
        measure: Some(new_rate_measurement(Timestamp::now())),
        sma: Some(new_sma(XFER_RATE_WINDOW)),
        ..Default::default()
    }
}

pub fn calc_avg(x: f64, y: f64, n1: i64, n2: i64) -> f64 {
    if n1 + n2 == 0 {
        return 0.0;
    }
    
    (x * n1 as f64 + y * n2 as f64) / (n1 + n2) as f64
}

pub fn new_sma(ln: i64) -> SMA {
    let mut ln = ln;
    if ln <= 0 {
        ln = DEFAULT_WINDOW_SIZE as i64;
    }
    SMA {
        buf: vec![0.0; ln as usize],
        window: ln as usize,
        idx: 0,
        ..Default::default()
    }
}

pub fn target_reset_header(arn: &str) -> String {
    format!("{}{}-{}", RESERVED_METADATA_PREFIX_LOWER, REPLICATION_RESET, arn)
}
