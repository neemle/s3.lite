//! Relocation step: see `reloc/mod.rs`.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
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
use s3lite_madmin as madmin;
use s3lite_s3client as s3c;
use crate::reloc::reserved::ReservedMetadataPrefixLower;

mod msgp_gen;
mod timed;
pub use timed::*;

/// ReplicationReset has reset id and timestamp of last reset operation
pub const ReplicationReset: &str = "replication-reset";

/// ReplicationStatus has internal replication status - stringified representation of target's replication status for all replication
/// activity initiated from this cluster
pub const ReplicationStatus: &str = "replication-status";

/// ReplicationTimestamp - the last time replication was initiated on this cluster for this object version
pub const ReplicationTimestamp: &str = "replication-timestamp";

/// ReplicaStatus - this header is present if a replica was received by this cluster for this object version
pub const ReplicaStatus: &str = "replica-status";

/// ReplicaTimestamp - the last time a replica was received by this cluster for this object version
pub const ReplicaTimestamp: &str = "replica-timestamp";

/// TaggingTimestamp - the last time a tag metadata modification happened on this cluster for this object version
pub const TaggingTimestamp: &str = "tagging-timestamp";

/// ObjectLockRetentionTimestamp - the last time a object lock metadata modification happened on this cluster for this object version
pub const ObjectLockRetentionTimestamp: &str = "objectlock-retention-timestamp";

/// ObjectLockLegalHoldTimestamp - the last time a legal hold metadata modification happened on this cluster for this object version
pub const ObjectLockLegalHoldTimestamp: &str = "objectlock-legalhold-timestamp";

/// ReplicationSsecChecksumHeader - the encrypted checksum of the SSE-C encrypted object.
pub const ReplicationSsecChecksumHeader: &str = "X-Minio-Replication-Ssec-Crc";

/// matches k1 with all keys, returns 'true' if one of them matches
pub fn equals(k1: &str, keys: &[&str]) -> bool {
    for k2 in keys.iter() {
        if k1.eq_ignore_ascii_case(k2) {
            return true;
        }
    }
    false
}

pub const minLargeObjSize: i64 = 128 * units::MIB as i64; // 128MiB

pub static replStatusRegex: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"([^=].*?)=([^,].*?);").unwrap());

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct replicateTargetDecision {
    pub Replicate: bool,     // Replicate to this target
    pub Synchronous: bool,   // Synchronous replication configured.
    pub Arn: String,         // ARN of replication target
    pub ID: String,
}

impl replicateTargetDecision {
    pub fn String(&self) -> String {
        format!("{};{};{};{}", self.Replicate, self.Synchronous, self.Arn, self.ID)
    }
}

pub fn newReplicateTargetDecision(arn: &str, replicate: bool, sync: bool) -> replicateTargetDecision {
    let d = replicateTargetDecision {
        Replicate: replicate,
        Synchronous: sync,
        Arn: arn.to_string(),
        ..Default::default()
    };
    d
}

/// ReplicateDecision represents replication decision for each target
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ReplicateDecision {
    pub targetsMap: HashMap<String, replicateTargetDecision>,
}

impl ReplicateDecision {
    /// ReplicateAny returns true if at least one target qualifies for replication
    pub fn ReplicateAny(&self) -> bool {
        for t in self.targetsMap.values() {
            if t.Replicate {
                return true;
            }
        }
        false
    }

    /// Synchronous returns true if at least one target qualifies for synchronous replication
    pub fn Synchronous(&self) -> bool {
        for t in self.targetsMap.values() {
            if t.Synchronous {
                return true;
            }
        }
        false
    }

    pub fn String(&self) -> String {
        let mut b = String::new();
        for (key, value) in self.targetsMap.iter() {
            b.push_str(&format!("{}={},", key, value.String()));
        }
        match b.strip_suffix(',') {
            Some(s) => s.to_string(),
            None => b,
        }
    }

    /// Set updates ReplicateDecision with target's replication decision
    pub fn Set(&mut self, t: replicateTargetDecision) {
        // (Go: nil map check; HashMap is always initialised)
        self.targetsMap.insert(t.Arn.clone(), t);
    }

    /// PendingStatus returns a stringified representation of internal replication status with all targets marked as `PENDING`
    pub fn PendingStatus(&self) -> String {
        let mut b = String::new();
        for k in self.targetsMap.values() {
            if k.Replicate {
                b.push_str(&format!("{}={};", k.Arn, replication::Pending.String()));
            }
        }
        b
    }
}

/// ResyncDecision is a struct representing a map with target's individual resync decisions
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ResyncDecision {
    pub targets: Option<HashMap<String, ResyncTargetDecision>>, // None == nil map
}

impl ResyncDecision {
    /// Empty returns true if no targets with resync decision present
    pub fn Empty(&self) -> bool {
        self.targets.is_none()
    }

    pub fn mustResync(&self) -> bool {
        if let Some(targets) = &self.targets {
            for v in targets.values() {
                if v.Replicate {
                    return true;
                }
            }
        }
        false
    }

    pub fn mustResyncTarget(&self, tgtArn: &str) -> bool {
        let targets = match &self.targets {
            None => return false,
            Some(t) => t,
        };
        let v = targets.get(tgtArn);
        match v {
            Some(v) => v.Replicate,
            None => false,
        }
    }
}

/// ResyncTargetDecision is struct that represents resync decision for this target
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ResyncTargetDecision {
    pub Replicate: bool,
    pub ResetID: String,
    pub ResetBeforeDate: Timestamp,
}

/// ReplicationState represents internal replication state
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ReplicationState {
    pub ReplicaTimeStamp: Timestamp,         // timestamp when last replica update was received
    pub ReplicaStatus: replication::StatusType,  // replica statusstringis
    pub DeleteMarker: bool,                      // represents DeleteMarker replication state
    pub ReplicationTimeStamp: Timestamp,     // timestamp when last replication activity happened
    pub ReplicationStatusInternal: String,       // stringified representation of all replication activity
    // VersionPurgeStatusInternal is internally in the format "arn1=PENDING;arn2=COMPLETED;"
    pub VersionPurgeStatusInternal: String,                      // stringified representation of all version purge statuses
    pub ReplicateDecisionStr: String,                            // stringified representation of replication decision for each target
    pub Targets: HashMap<String, replication::StatusType>,       // map of ARN->replication status for ongoing replication activity
    pub PurgeTargets: HashMap<String, VersionPurgeStatusType>,   // map of ARN->VersionPurgeStatus for all the targets
    pub ResetStatusesMap: HashMap<String, String>,               // map of ARN-> stringified reset id and timestamp for all the targets
}

impl ReplicationState {
    /// Equal returns true if replication state is identical for version purge statuses and (replica)tion statuses.
    pub fn Equal(&self, o: &ReplicationState) -> bool {
        self.ReplicaStatus == o.ReplicaStatus &&
            self.ReplicationStatusInternal == o.ReplicationStatusInternal &&
            self.VersionPurgeStatusInternal == o.VersionPurgeStatusInternal
    }

    /// CompositeReplicationStatus returns overall replication status for the object version being replicated.
    pub fn CompositeReplicationStatus(&self) -> replication::StatusType {
        let st = replication::StatusType::default();
        if self.ReplicationStatusInternal != "" {
            let cur = replication::StatusType(self.ReplicationStatusInternal.clone());
            if cur == *replication::Pending || cur == *replication::Completed || cur == *replication::Failed || cur == *replication::Replica {
                // for backward compatibility
                return replication::StatusType(self.ReplicationStatusInternal.clone());
            } else {
                let replStatus = getCompositeReplicationStatus(&self.Targets);
                // return REPLICA status if replica received timestamp is later than replication timestamp
                // provided object replication completed for all targets.
                if self.ReplicaTimeStamp == Timestamp::epoch() || self.ReplicaTimeStamp.is_zero() {
                    return replStatus;
                }
                if replStatus == *replication::Completed && self.ReplicaTimeStamp > self.ReplicationTimeStamp {
                    return self.ReplicaStatus.clone();
                }
                return replStatus.clone();
            }
        } else if !self.ReplicaStatus.Empty() {
            return self.ReplicaStatus.clone();
        } else {
            return st;
        }
    }

    /// CompositeVersionPurgeStatus returns overall replication purge status for the permanent delete being replicated.
    pub fn CompositeVersionPurgeStatus(&self) -> VersionPurgeStatusType {
        let cur = replication::VersionPurgeStatusType(self.VersionPurgeStatusInternal.clone());
        if cur == *replication::VersionPurgePending || cur == *replication::VersionPurgeComplete || cur == *replication::VersionPurgeFailed {
            // for backward compatibility
            replication::VersionPurgeStatusType(self.VersionPurgeStatusInternal.clone())
        } else {
            getCompositeVersionPurgeStatus(&self.PurgeTargets)
        }
    }
}

/// constructs a replication status map from string representation
pub fn replicationStatusesMap(s: &str) -> HashMap<String, replication::StatusType> {
    let mut targets: HashMap<String, replication::StatusType> = HashMap::new();
    for repStatMatch in replStatusRegex.captures_iter(s) {
        if repStatMatch.len() != 3 {
            continue;
        }
        let status = replication::StatusType(repStatMatch[2].to_string());
        targets.insert(repStatMatch[1].to_string(), status);
    }
    targets
}

/// constructs a version purge status map from string representation
pub fn versionPurgeStatusesMap(s: &str) -> HashMap<String, VersionPurgeStatusType> {
    let mut targets: HashMap<String, VersionPurgeStatusType> = HashMap::new();
    for purgeStatusMatch in replStatusRegex.captures_iter(s) {
        if purgeStatusMatch.len() != 3 {
            continue;
        }
        targets.insert(purgeStatusMatch[1].to_string(), replication::VersionPurgeStatusType(purgeStatusMatch[2].to_string()));
    }
    targets
}

/// return the overall replication status for all the targets
pub fn getCompositeReplicationStatus(m: &HashMap<String, replication::StatusType>) -> replication::StatusType {
    if m.len() == 0 {
        return replication::StatusType("".to_string());
    }
    let mut completed = 0;
    for v in m.values() {
        if *v == *replication::Failed {
            return replication::Failed.clone();
        } else if *v == *replication::Completed {
            completed += 1;
        }
    }
    if completed == m.len() {
        return replication::Completed.clone();
    }
    replication::Pending.clone()
}

/// return the overall version purge status for all the targets
pub fn getCompositeVersionPurgeStatus(m: &HashMap<String, VersionPurgeStatusType>) -> VersionPurgeStatusType {
    if m.len() == 0 {
        return replication::VersionPurgeStatusType("".to_string());
    }
    let mut completed = 0;
    for v in m.values() {
        if *v == *replication::VersionPurgeFailed {
            return replication::VersionPurgeFailed.clone();
        } else if *v == *replication::VersionPurgeComplete {
            completed += 1;
        }
    }
    if completed == m.len() {
        return replication::VersionPurgeComplete.clone();
    }
    replication::VersionPurgePending.clone()
}

/// VersionPurgeStatusType represents status of a versioned delete or permanent delete w.r.t bucket replication
pub type VersionPurgeStatusType = replication::VersionPurgeStatusType;

// beta is the weight used to calculate exponential moving average
pub const beta: f64 = 0.1; // Number of averages considered = 1/(1-beta)

// rateMeasurementData is the part of rateMeasurement guarded by `lock`.
// TODO(port): Go keeps these fields next to the mutex; Rust folds them into the lock.
pub struct rateMeasurementData {
    pub startTime: Timestamp, // Start time for window
    pub expMovingAvg: f64, // Previously calculated exponential moving average
}

pub struct rateMeasurement {
    pub lock: Mutex<rateMeasurementData>,
    pub bytesSinceLastWindow: AtomicU64, // Total bytes since last window was processed
}

// newRateMeasurement creates a new instance of the measurement with the initial start time.
pub fn newRateMeasurement(initTime: Timestamp) -> Arc<rateMeasurement> {
    Arc::new(rateMeasurement {
        lock: Mutex::new(rateMeasurementData { startTime: initTime, expMovingAvg: 0.0 }),
        bytesSinceLastWindow: AtomicU64::new(0),
    })
}

impl rateMeasurement {
    // incrementBytes add bytes reported for a bucket/target.
    pub fn incrementBytes(&self, bytes: u64) {
        self.bytesSinceLastWindow.fetch_add(bytes, Ordering::SeqCst);
    }

    // updateExponentialMovingAverage processes the measurements captured so far.
    pub fn updateExponentialMovingAverage(&self, endTime: Timestamp) {
        // Calculate aggregate avg bandwidth and exp window avg
        let mut m = self.lock.lock();
        // defer: m.startTime = endTime; m.lock.Unlock()
        let r: () = (|| {
            if m.startTime.is_zero() {
                return;
            }

            if endTime < m.startTime {
                return;
            }

            let d = endTime - m.startTime;
            let duration = d.num_nanoseconds().unwrap_or(i64::MAX) as f64 / 1e9;

            let bytesSinceLastWindow = self.bytesSinceLastWindow.swap(0, Ordering::SeqCst);

            if m.expMovingAvg == 0.0 {
                // Should address initial calculation and should be fine for resuming from 0
                m.expMovingAvg = bytesSinceLastWindow as f64 / duration;
                return;
            }

            let increment = bytesSinceLastWindow as f64 / duration;
            m.expMovingAvg = exponentialMovingAverage(beta, m.expMovingAvg, increment);
        })();
        m.startTime = endTime;
    }

    // getExpMovingAvgBytesPerSecond returns the exponential moving average for the bucket/target in bytes
    pub fn getExpMovingAvgBytesPerSecond(&self) -> f64 {
        let m = self.lock.lock();
        m.expMovingAvg
    }
}

// exponentialMovingAverage calculates the exponential moving average
pub fn exponentialMovingAverage(beta_: f64, previousAvg: f64, incrementAvg: f64) -> f64 {
    (1.0 - beta_) * incrementAvg + beta_ * previousAvg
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
    pub fn update(&self, v: f64) {
        let mut s = self.0.lock();
        s.count += 1;
        s.mean += (v - s.mean) / s.count as f64;
        s.max = if s.count == 1 { v } else { s.max.max(v) };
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
    pub Curr: i32,
    #[serde(rename = "avg")]
    pub Avg: f32,
    #[serde(rename = "max")]
    pub Max: i32,
    #[serde(skip)]
    pub hist: RunningStat,
}

impl ActiveWorkerStat {
    // update curr and max workers; `curr` is the number of active workers of the replication pool (0 when there is no pool yet).
    pub fn update_from(&mut self, curr: i32) {
        let a = self;
        a.Curr = curr;
        a.hist.update(a.Curr as f64);
        a.Avg = a.hist.mean() as f32;
        a.Max = a.hist.max() as i32;
    }

    pub fn get(&self) -> ActiveWorkerStat {
        let a = self;
        let w = ActiveWorkerStat {
            Curr: a.Curr,
            Avg: a.Avg,
            Max: a.Max,
            ..Default::default()
        };
        w
    }
}

// QStat holds queue stats for replication
#[derive(Default, Clone, Copy, Serialize, Deserialize)]
pub struct QStat {
    #[serde(rename = "count", serialize_with = "ser_go_float")]
    pub Count: f64,
    #[serde(rename = "bytes", serialize_with = "ser_go_float")]
    pub Bytes: f64,
}

/// Go marshals an integral float64 as `12`, not `12.0`.
fn ser_go_float<S: serde::Serializer>(v: &f64, s: S) -> std::result::Result<S::Ok, S::Error> {
    if v.fract() == 0.0 && v.abs() < 1e15 { s.serialize_i64(*v as i64) } else { s.serialize_f64(*v) }
}

impl QStat {
    pub fn add(&self, o: QStat) -> QStat {
        QStat { Bytes: self.Bytes + o.Bytes, Count: self.Count + o.Count }
    }
}

// InQueueMetric holds queue stats for replication
// TODO(port): msgp short names (cq/aq/pq) are accepted as aliases only
#[derive(Default, Clone, Copy, Serialize, Deserialize)]
pub struct InQueueMetric {
    #[serde(rename = "curr", alias = "cq")]
    pub Curr: QStat,
    #[serde(rename = "avg", alias = "aq")]
    pub Avg: QStat,
    #[serde(rename = "max", alias = "pq")]
    pub Max: QStat,
}

impl InQueueMetric {
    pub fn merge(&self, o: InQueueMetric) -> InQueueMetric {
        let qm = self;
        InQueueMetric {
            Curr: qm.Curr.add(o.Curr),
            Avg: qm.Avg.add(o.Avg),
            Max: qm.Max.add(o.Max),
        }
    }
}

// XferStats has transfer stats for replication
#[derive(Default, Serialize, Deserialize)]
pub struct XferStats {
    #[serde(rename = "currRate", alias = "cr")]
    pub Curr: f64,
    #[serde(rename = "avgRate", alias = "av")]
    pub Avg: f64,
    #[serde(rename = "peakRate", alias = "p")]
    pub Peak: f64,
    #[serde(rename = "n")]
    pub N: i64,
    #[serde(skip)]
    pub measure: Option<Arc<rateMeasurement>>,
    #[serde(skip)]
    pub sma: Option<SMA>,
}

impl Clone for XferStats {
    fn clone(&self) -> XferStats {
        XferStats::Clone(self)
    }
}

impl XferStats {
    // Clone returns a copy of XferStats
    pub fn Clone(&self) -> XferStats {
        let rx = self;
        let curr = rx.curr();
        let mut peak = rx.Peak;
        if curr > peak {
            peak = curr;
        }
        XferStats {
            Curr: curr,
            Avg: rx.Avg,
            Peak: peak,
            N: rx.N,
            measure: rx.measure.clone(),
            sma: None,
        }
    }
}

pub fn newXferStats() -> XferStats {
    XferStats {
        measure: Some(newRateMeasurement(Timestamp::now())),
        sma: Some(newSMA(50)),
        ..Default::default()
    }
}

impl XferStats {
    pub fn String(&self) -> String {
        let rx = self;
        format!("curr={:.6} avg={:.6}, peak={:.6}", rx.curr(), rx.Avg, rx.Peak)
    }

    pub fn curr(&self) -> f64 {
        let rx = self;
        if rx.measure.is_none() {
            return 0.0;
        }
        rx.measure.as_ref().unwrap().getExpMovingAvgBytesPerSecond()
    }

    pub fn merge(&self, o: &XferStats) -> XferStats {
        let rx = self;
        let curr = calcAvg(rx.curr(), o.curr(), rx.N, o.N);
        let mut peak = rx.Peak;
        if o.Peak > peak {
            peak = o.Peak;
        }
        if curr > peak {
            peak = curr;
        }
        XferStats {
            Avg: calcAvg(rx.Avg, o.Avg, rx.N, o.N),
            Peak: peak,
            Curr: curr,
            measure: rx.measure.clone(),
            N: rx.N + o.N,
            sma: None,
        }
    }
}

impl std::fmt::Display for XferStats {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.String())
    }
}

pub fn calcAvg(x: f64, y: f64, n1: i64, n2: i64) -> f64 {
    if n1 + n2 == 0 {
        return 0.0;
    }
    let avg = (x * n1 as f64 + y * n2 as f64) / (n1 + n2) as f64;
    avg
}

impl XferStats {
    // Add a new transfer
    pub fn addSize(&mut self, sz: i64, t: Duration) {
        let rx = self;
        if rx.measure.is_none() {
            rx.measure = Some(newRateMeasurement(Timestamp::now()));
        }
        rx.measure.as_ref().unwrap().incrementBytes(sz as u64);
        rx.Curr = rx.measure.as_ref().unwrap().getExpMovingAvgBytesPerSecond();
        rx.sma.as_mut().unwrap().addSample(rx.Curr);
        rx.Avg = rx.sma.as_ref().unwrap().simpleMovingAvg();
        if rx.Curr > rx.Peak {
            rx.Peak = rx.Curr;
        }
        rx.N += 1;
    }
}

// ReplicationMRFStats holds stats of MRF backlog saved to disk in the last 5 minutes
// and number of entries that failed replication after 3 retries
#[derive(Default, Clone, Serialize, Deserialize)]
pub struct ReplicationMRFStats {
    #[serde(rename = "failedCount_last5min")]
    pub LastFailedCount: u64,
    // Count of unreplicated entries that were dropped after MRF retry limit reached since cluster start.
    #[serde(rename = "droppedCount_since_uptime")]
    pub TotalDroppedCount: u64,
    // Bytes of unreplicated entries that were dropped after MRF retry limit reached since cluster start.
    #[serde(rename = "droppedBytes_since_uptime")]
    pub TotalDroppedBytes: u64,
}

// SMA struct for calculating simple moving average
#[derive(Default, Clone, Serialize, Deserialize)]
pub struct SMA {
    pub buf: Vec<f64>,
    pub window: usize, // len of buf
    pub idx: usize, // current index in buf
    pub CAvg: f64, // cumulative average
    pub prevSMA: f64,
    pub filledBuf: bool,
}

pub fn newSMA(ln: i64) -> SMA {
    let mut ln = ln;
    if ln <= 0 {
        ln = defaultWindowSize as i64;
    }
    SMA {
        buf: vec![0.0; ln as usize],
        window: ln as usize,
        idx: 0,
        ..Default::default()
    }
}

impl SMA {
    pub fn addSample(&mut self, next: f64) {
        let s = self;
        let prev = s.buf[s.idx];
        s.buf[s.idx] = next;

        if s.filledBuf {
            s.prevSMA += (next - prev) / s.window as f64;
            s.CAvg += (next - s.CAvg) / s.window as f64;
        } else {
            s.CAvg = s.simpleMovingAvg();
            s.prevSMA = s.CAvg;
        }
        if s.idx == s.window - 1 {
            s.filledBuf = true;
        }
        s.idx = (s.idx + 1) % s.window;
    }

    pub fn simpleMovingAvg(&self) -> f64 {
        let s = self;
        if s.filledBuf {
            return s.prevSMA;
        }
        let mut tot: f64 = 0.0;
        for r in s.buf.iter() {
            tot += *r;
        }
        tot / (s.idx + 1) as f64
    }
}

pub const defaultWindowSize: usize = 10;

pub fn targetResetHeader(arn: &str) -> String {
    format!("{}{}-{}", ReservedMetadataPrefixLower, ReplicationReset, arn)
}
