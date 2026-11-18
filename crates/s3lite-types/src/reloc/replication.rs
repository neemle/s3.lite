//! Relocation step: see `reloc/mod.rs`.
#![warn(unused_must_use)]
use s3lite_time::Timestamp;
use crate::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use std::sync::atomic::{AtomicU64, Ordering};
use parking_lot::Mutex;
use std::sync::LazyLock;
use regex::Regex;
use s3lite_msgp as msgp;
use s3lite_kernel::domain::kernel::{units};
use s3lite_bucket_rules::domain::bucket_rules::replication;
use s3lite_admin_types as admin_types;
use s3lite_s3client as s3c;
use crate::reloc::reserved::RESERVED_METADATA_PREFIX_LOWER;

mod msgp_gen;
mod timed;
pub use timed::*;

/// ReplicationReset has reset id and timestamp of last reset operation
pub const REPLICATION_RESET: &str = "replication-reset";

/// ReplicationStatus has internal replication status - stringified representation of target's replication status for all replication
/// activity initiated from this cluster
pub const REPLICATION_STATUS: &str = "replication-status";

/// ReplicationTimestamp - the last time replication was initiated on this cluster for this object version
pub const REPLICATION_TIMESTAMP: &str = "replication-timestamp";

/// ReplicaStatus - this header is present if a replica was received by this cluster for this object version
pub const REPLICA_STATUS: &str = "replica-status";

/// ReplicaTimestamp - the last time a replica was received by this cluster for this object version
pub const REPLICA_TIMESTAMP: &str = "replica-timestamp";

/// TaggingTimestamp - the last time a tag metadata modification happened on this cluster for this object version
pub const TAGGING_TIMESTAMP: &str = "tagging-timestamp";

/// ObjectLockRetentionTimestamp - the last time a object lock metadata modification happened on this cluster for this object version
pub const OBJECT_LOCK_RETENTION_TIMESTAMP: &str = "objectlock-retention-timestamp";

/// ObjectLockLegalHoldTimestamp - the last time a legal hold metadata modification happened on this cluster for this object version
pub const OBJECT_LOCK_LEGAL_HOLD_TIMESTAMP: &str = "objectlock-legalhold-timestamp";

/// ReplicationSsecChecksumHeader - the encrypted checksum of the SSE-C encrypted object.
pub const REPLICATION_SSEC_CHECKSUM_HEADER: &str = "X-Minio-Replication-Ssec-Crc";

/// matches k1 with all keys, returns 'true' if one of them matches
pub fn equals(k1: &str, keys: &[&str]) -> bool {
    for k2 in keys.iter() {
        if k1.eq_ignore_ascii_case(k2) {
            return true;
        }
    }
    false
}

pub const MIN_LARGE_OBJ_SIZE: i64 = 128 * units::MIB as i64; // 128MiB

pub static REPL_STATUS_REGEX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"([^=].*?)=([^,].*?);").unwrap());

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "replicateTargetDecision")]
pub struct ReplicateTargetDecision {
    #[serde(rename = "Replicate")]
    pub replicate: bool,     // Replicate to this target
    #[serde(rename = "Synchronous")]
    pub synchronous: bool,   // Synchronous replication configured.
    #[serde(rename = "Arn")]
    pub arn: String,         // ARN of replication target
    #[serde(rename = "ID")]
    pub id: String,
}

impl ReplicateTargetDecision {
    pub fn string(&self) -> String {
        format!("{};{};{};{}", self.replicate, self.synchronous, self.arn, self.id)
    }
}

pub fn new_replicate_target_decision(arn: &str, replicate: bool, sync: bool) -> ReplicateTargetDecision {
    
    ReplicateTargetDecision {
        replicate: replicate,
        synchronous: sync,
        arn: arn.to_string(),
        ..Default::default()
    }
}

/// ReplicateDecision represents replication decision for each target
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ReplicateDecision {
    #[serde(rename = "targetsMap")]
    pub targets_map: HashMap<String, ReplicateTargetDecision>,
}

impl ReplicateDecision {
    /// ReplicateAny returns true if at least one target qualifies for replication
    pub fn replicate_any(&self) -> bool {
        for target in self.targets_map.values() {
            if target.replicate {
                return true;
            }
        }
        false
    }

    /// Synchronous returns true if at least one target qualifies for synchronous replication
    pub fn synchronous(&self) -> bool {
        for target in self.targets_map.values() {
            if target.synchronous {
                return true;
            }
        }
        false
    }

    pub fn string(&self) -> String {
        let mut buffer = String::new();
        for (key, value) in self.targets_map.iter() {
            buffer.push_str(&format!("{}={},", key, value.string()));
        }
        match buffer.strip_suffix(',') {
            Some(text) => text.to_string(),
            None => buffer,
        }
    }

    /// Set updates ReplicateDecision with target's replication decision
    pub fn set(&mut self, target: ReplicateTargetDecision) {
        // (Go: nil map check; HashMap is always initialised)
        self.targets_map.insert(target.arn.clone(), target);
    }

    /// PendingStatus returns a stringified representation of internal replication status with all targets marked as `PENDING`
    pub fn pending_status(&self) -> String {
        let mut buffer = String::new();
        for k in self.targets_map.values() {
            if k.replicate {
                buffer.push_str(&format!("{}={};", k.arn, replication::PENDING.string()));
            }
        }
        buffer
    }
}

/// ResyncDecision is a struct representing a map with target's individual resync decisions
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ResyncDecision {
    pub targets: Option<HashMap<String, ResyncTargetDecision>>, // None == nil map
}

impl ResyncDecision {
    /// Empty returns true if no targets with resync decision present
    pub fn empty(&self) -> bool {
        self.targets.is_none()
    }

    pub fn must_resync(&self) -> bool {
        self.targets.as_ref().is_some_and(|targets| targets.values().any(|target| target.replicate))
    }

    pub fn must_resync_target(&self, tgt_arn: &str) -> bool {
        let Some(targets) = &self.targets else {
            return false;
        };
        let target = targets.get(tgt_arn);
        target.is_some_and(|target| target.replicate)
    }
}

/// ResyncTargetDecision is struct that represents resync decision for this target
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ResyncTargetDecision {
    #[serde(rename = "Replicate")]
    pub replicate: bool,
    #[serde(rename = "ResetID")]
    pub reset_id: String,
    #[serde(rename = "ResetBeforeDate")]
    pub reset_before_date: Timestamp,
}

/// ReplicationState represents internal replication state
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ReplicationState {
    #[serde(rename = "ReplicaTimeStamp")]
    pub replica_time_stamp: Timestamp,         // timestamp when last replica update was received
    #[serde(rename = "ReplicaStatus")]
    pub replica_status: replication::StatusType,  // replica statusstringis
    #[serde(rename = "DeleteMarker")]
    pub delete_marker: bool,                      // represents DeleteMarker replication state
    #[serde(rename = "ReplicationTimeStamp")]
    pub replication_time_stamp: Timestamp,     // timestamp when last replication activity happened
    #[serde(rename = "ReplicationStatusInternal")]
    pub replication_status_internal: String,       // stringified representation of all replication activity
    // VersionPurgeStatusInternal is internally in the format "arn1=PENDING;arn2=COMPLETED;"
    #[serde(rename = "VersionPurgeStatusInternal")]
    pub version_purge_status_internal: String,                      // stringified representation of all version purge statuses
    #[serde(rename = "ReplicateDecisionStr")]
    pub replicate_decision_str: String,                            // stringified representation of replication decision for each target
    #[serde(rename = "Targets")]
    pub targets: HashMap<String, replication::StatusType>,       // map of ARN->replication status for ongoing replication activity
    #[serde(rename = "PurgeTargets")]
    pub purge_targets: HashMap<String, VersionPurgeStatusType>,   // map of ARN->VersionPurgeStatus for all the targets
    #[serde(rename = "ResetStatusesMap")]
    pub reset_statuses_map: HashMap<String, String>,               // map of ARN-> stringified reset id and timestamp for all the targets
}

impl ReplicationState {
    /// Equal returns true if replication state is identical for version purge statuses and (replica)tion statuses.
    pub fn equal(&self, other: &ReplicationState) -> bool {
        self.replica_status == other.replica_status &&
            self.replication_status_internal == other.replication_status_internal &&
            self.version_purge_status_internal == other.version_purge_status_internal
    }

    /// CompositeReplicationStatus returns overall replication status for the object version being replicated.
    pub fn composite_replication_status(&self) -> replication::StatusType {
        if self.replication_status_internal != "" {
            let current = replication::StatusType(self.replication_status_internal.clone());
            let known = [&*replication::PENDING, &*replication::COMPLETED, &*replication::FAILED, &*replication::REPLICA];
            if known.iter().any(|k| current == **k) {
                // for backward compatibility
                return current;
            }
            return self.composite_from_targets();
        }
        if !self.replica_status.empty() {
            return self.replica_status.clone();
        }
        replication::StatusType::default()
    }

    /// The overall status derived from the per-target statuses.
    fn composite_from_targets(&self) -> replication::StatusType {
        let repl_status = get_composite_replication_status(&self.targets);
        // return REPLICA status if replica received timestamp is later than replication timestamp
        // provided object replication completed for all targets.
        if self.replica_time_stamp == Timestamp::epoch() || self.replica_time_stamp.is_zero() {
            return repl_status;
        }
        if repl_status == *replication::COMPLETED && self.replica_time_stamp > self.replication_time_stamp {
            return self.replica_status.clone();
        }
        repl_status
    }

    /// CompositeVersionPurgeStatus returns overall replication purge status for the permanent delete being replicated.
    pub fn composite_version_purge_status(&self) -> VersionPurgeStatusType {
        let current = replication::VersionPurgeStatusType(self.version_purge_status_internal.clone());
        if current == *replication::VERSION_PURGE_PENDING || current == *replication::VERSION_PURGE_COMPLETE || current == *replication::VERSION_PURGE_FAILED {
            // for backward compatibility
            replication::VersionPurgeStatusType(self.version_purge_status_internal.clone())
        } else {
            get_composite_version_purge_status(&self.purge_targets)
        }
    }
}

/// constructs a replication status map from string representation
pub fn replication_statuses_map(text: &str) -> HashMap<String, replication::StatusType> {
    let mut targets: HashMap<String, replication::StatusType> = HashMap::new();
    for rep_stat_match in REPL_STATUS_REGEX.captures_iter(text) {
        if rep_stat_match.len() != 3 {
            continue;
        }
        let status = replication::StatusType(rep_stat_match[2].to_string());
        targets.insert(rep_stat_match[1].to_string(), status);
    }
    targets
}

/// constructs a version purge status map from string representation
pub fn version_purge_statuses_map(text: &str) -> HashMap<String, VersionPurgeStatusType> {
    let mut targets: HashMap<String, VersionPurgeStatusType> = HashMap::new();
    for purge_status_match in REPL_STATUS_REGEX.captures_iter(text) {
        if purge_status_match.len() != 3 {
            continue;
        }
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

/// VersionPurgeStatusType represents status of a versioned delete or permanent delete w.r.t bucket replication
pub type VersionPurgeStatusType = replication::VersionPurgeStatusType;

// beta is the weight used to calculate exponential moving average
pub const BETA: f64 = 0.1; // Number of averages considered = 1/(1-beta)

// rateMeasurementData is the part of rateMeasurement guarded by `lock`.
// TODO(port): Go keeps these fields next to the mutex; Rust folds them into the lock.
pub struct RateMeasurementData {
    pub start_time: Timestamp, // Start time for window
    pub exp_moving_avg: f64, // Previously calculated exponential moving average
}

pub struct RateMeasurement {
    pub lock: Mutex<RateMeasurementData>,
    pub bytes_since_last_window: AtomicU64, // Total bytes since last window was processed
}

// newRateMeasurement creates a new instance of the measurement with the initial start time.
pub fn new_rate_measurement(init_time: Timestamp) -> Arc<RateMeasurement> {
    Arc::new(RateMeasurement {
        lock: Mutex::new(RateMeasurementData { start_time: init_time, exp_moving_avg: 0.0 }),
        bytes_since_last_window: AtomicU64::new(0),
    })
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

// exponentialMovingAverage calculates the exponential moving average
pub fn exponential_moving_average(beta_: f64, previous_avg: f64, increment_avg: f64) -> f64 {
    (1.0 - beta_) * increment_avg + beta_ * previous_avg
}

// RunningStat keeps the mean and the maximum of every value reported so far (the replication queue and worker gauges are
// sampled every few seconds, so exact all-time figures cost three numbers).
#[derive(Debug, Default)]
pub struct RunningStat(Mutex<RunningStatInner>);

#[derive(Debug, Default, Clone, Copy)]
struct RunningStatInner {
    count: u64,
    mean: f64,
    max: f64,
}

impl RunningStat {
    pub fn update(&self, value: f64) {
        let mut state = self.0.lock();
        state.count += 1;
        state.mean += (value - state.mean) / state.count as f64;
        state.max = if state.count == 1 { value } else { state.max.max(value) };
    }

    pub fn mean(&self) -> f64 {
        self.0.lock().mean
    }

    pub fn max(&self) -> f64 {
        self.0.lock().max
    }
}

impl Clone for RunningStat {
    fn clone(&self) -> Self {
        RunningStat(Mutex::new(*self.0.lock()))
    }
}

// ActiveWorkerStat is stat for active replication workers
#[derive(Default, Clone, Serialize, Deserialize)]
pub struct ActiveWorkerStat {
    #[serde(rename = "curr")]
    pub curr: i32,
    #[serde(rename = "avg")]
    pub avg: f32,
    #[serde(rename = "max")]
    pub max: i32,
    #[serde(skip)]
    pub hist: RunningStat,
}

impl ActiveWorkerStat {
    // update curr and max workers; `curr` is the number of active workers of the replication pool (0 when there is no pool yet).
    pub fn update_from(&mut self, curr: i32) {
        let active_worker_stat = self;
        active_worker_stat.curr = curr;
        active_worker_stat.hist.update(active_worker_stat.curr as f64);
        active_worker_stat.avg = active_worker_stat.hist.mean() as f32;
        active_worker_stat.max = active_worker_stat.hist.max() as i32;
    }

    pub fn get(&self) -> ActiveWorkerStat {
        let active_worker_stat = self;
        
        ActiveWorkerStat {
            curr: active_worker_stat.curr,
            avg: active_worker_stat.avg,
            max: active_worker_stat.max,
            ..Default::default()
        }
    }
}

// QStat holds queue stats for replication
#[derive(Default, Clone, Copy, Serialize, Deserialize)]
pub struct QStat {
    #[serde(rename = "count", serialize_with = "ser_go_float")]
    pub count: f64,
    #[serde(rename = "bytes", serialize_with = "ser_go_float")]
    pub bytes: f64,
}

/// Go marshals an integral float64 as `12`, not `12.0`.
fn ser_go_float<S: serde::Serializer>(value: &f64, serializer: S) -> std::result::Result<S::Ok, S::Error> {
    if value.fract() == 0.0 && value.abs() < 1e15 { serializer.serialize_i64(*value as i64) } else { serializer.serialize_f64(*value) }
}

impl QStat {
    pub fn add(&self, other: QStat) -> QStat {
        QStat { bytes: self.bytes + other.bytes, count: self.count + other.count }
    }
}

// InQueueMetric holds queue stats for replication
// TODO(port): msgp short names (cq/aq/pq) are accepted as aliases only
#[derive(Default, Clone, Copy, Serialize, Deserialize)]
pub struct InQueueMetric {
    #[serde(rename = "curr", alias = "cq")]
    pub curr: QStat,
    #[serde(rename = "avg", alias = "aq")]
    pub avg: QStat,
    #[serde(rename = "max", alias = "pq")]
    pub max: QStat,
}

impl InQueueMetric {
    pub fn merge(&self, other: InQueueMetric) -> InQueueMetric {
        let qm = self;
        InQueueMetric {
            curr: qm.curr.add(other.curr),
            avg: qm.avg.add(other.avg),
            max: qm.max.add(other.max),
        }
    }
}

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

pub fn new_xfer_stats() -> XferStats {
    XferStats {
        measure: Some(new_rate_measurement(Timestamp::now())),
        sma: Some(new_sma(50)),
        ..Default::default()
    }
}

impl XferStats {
    pub fn string(&self) -> String {
        let receiver = self;
        format!("curr={:.6} avg={:.6}, peak={:.6}", receiver.curr(), receiver.avg, receiver.peak)
    }

    pub fn curr(&self) -> f64 {
        let receiver = self;
        if receiver.measure.is_none() {
            return 0.0;
        }
        receiver.measure.as_ref().unwrap().get_exp_moving_avg_bytes_per_second()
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

pub fn calc_avg(x: f64, y: f64, n1: i64, n2: i64) -> f64 {
    if n1 + n2 == 0 {
        return 0.0;
    }
    
    (x * n1 as f64 + y * n2 as f64) / (n1 + n2) as f64
}

impl XferStats {
    // Add a new transfer
    pub fn add_size(&mut self, size: i64, _t: Duration) {
        let receiver = self;
        if receiver.measure.is_none() {
            receiver.measure = Some(new_rate_measurement(Timestamp::now()));
        }
        receiver.measure.as_ref().unwrap().increment_bytes(size as u64);
        receiver.curr = receiver.measure.as_ref().unwrap().get_exp_moving_avg_bytes_per_second();
        receiver.sma.as_mut().unwrap().add_sample(receiver.curr);
        receiver.avg = receiver.sma.as_ref().unwrap().simple_moving_avg();
        if receiver.curr > receiver.peak {
            receiver.peak = receiver.curr;
        }
        receiver.n += 1;
    }
}

// ReplicationMRFStats holds stats of MRF backlog saved to disk in the last 5 minutes
// and number of entries that failed replication after 3 retries
#[derive(Default, Clone, Serialize, Deserialize)]
pub struct ReplicationMRFStats {
    #[serde(rename = "failedCount_last5min")]
    pub last_failed_count: u64,
    // Count of unreplicated entries that were dropped after MRF retry limit reached since cluster start.
    #[serde(rename = "droppedCount_since_uptime")]
    pub total_dropped_count: u64,
    // Bytes of unreplicated entries that were dropped after MRF retry limit reached since cluster start.
    #[serde(rename = "droppedBytes_since_uptime")]
    pub total_dropped_bytes: u64,
}

// SMA struct for calculating simple moving average
#[derive(Default, Clone, Serialize, Deserialize)]
pub struct SMA {
    pub buf: Vec<f64>,
    pub window: usize, // len of buf
    pub idx: usize, // current index in buf
    #[serde(rename = "CAvg")]
    pub c_avg: f64, // cumulative average
    #[serde(rename = "prevSMA")]
    pub prev_sma: f64,
    #[serde(rename = "filledBuf")]
    pub filled_buf: bool,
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

pub const DEFAULT_WINDOW_SIZE: usize = 10;

pub fn target_reset_header(arn: &str) -> String {
    format!("{}{}-{}", RESERVED_METADATA_PREFIX_LOWER, REPLICATION_RESET, arn)
}
