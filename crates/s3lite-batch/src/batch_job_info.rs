//! The persisted record of a batch job and the metrics that collect them (the types stay with their impl blocks).
#![warn(unused_must_use)]
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use std::collections::HashMap;

//msgp:ignore batchJobMetrics
#[derive(Default)]
pub struct BatchJobMetrics {
    // sync.RWMutex embedded in Go; the lock wraps the map here
    pub metrics: parking_lot::RwLock<HashMap<String, BatchJobInfo>>,
}

// batchJobInfo current batch replication information
// (json:"-" fields: Version, Bucket, Object are persisted by msgpack but omitted from JSON, see batchJobInfoJSON)
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename = "batchJobInfo")]
pub struct BatchJobInfo {
    #[serde(skip)] // json:"-" msg:"-"
    pub mu: Arc<parking_lot::RwLock<()>>,

    #[serde(rename = "Version", default)] // json:"-" msg:"v"
    pub version: i64,
    #[serde(rename = "jobID", default)] // msg:"jid"
    pub job_id: String,
    #[serde(rename = "jobType", default)] // msg:"jt"
    pub job_type: String,
    #[serde(rename = "startTime", default)] // msg:"st"
    pub start_time: Timestamp,
    #[serde(rename = "lastUpdate", default)] // msg:"lu"
    pub last_update: Timestamp,
    #[serde(rename = "retryAttempts", default)] // msg:"ra"
    pub retry_attempts: i64,
    #[serde(rename = "attempts", default)] // msg:"at"
    pub attempts: i64,

    #[serde(rename = "complete", default)] // msg:"cmp"
    pub complete: bool,
    #[serde(rename = "failed", default)] // msg:"fld"
    pub failed: bool,

    // Last bucket/object batch replicated
    #[serde(rename = "Bucket", default)] // json:"-" msg:"lbkt"
    pub bucket: String,
    #[serde(rename = "Object", default)] // json:"-" msg:"lobj"
    pub object: String,

    // Verbose information
    #[serde(rename = "objects", default)] // msg:"ob"
    pub objects: i64,
    #[serde(rename = "deleteMarkers", default)] // msg:"dm"
    pub delete_markers: i64,
    #[serde(rename = "objectsFailed", default)] // msg:"obf"
    pub objects_failed: i64,
    #[serde(rename = "deleteMarkersFailed", default)] // msg:"dmf"
    pub delete_markers_failed: i64,
    #[serde(rename = "bytesTransferred", default)] // msg:"bt"
    pub bytes_transferred: i64,
    #[serde(rename = "bytesFailed", default)] // msg:"bf"
    pub bytes_failed: i64,

    // Versions the job left in place because Object Lock protects them,
    // and keys it refused as a whole for the same reason. A job that
    // completes with them has not acted on those versions.
    #[serde(rename = "versionsSkippedLocked", default)] // msg:"vsl"
    pub versions_skipped_locked: i64,
    #[serde(rename = "keysRefused", default)] // msg:"kr"
    pub keys_refused: i64,

    // FailureReason is set when the job was refused for its submitter. It
    // ends the job: a job that has one does not run again.
    #[serde(rename = "failureReason", skip_serializing_if = "String::is_empty", default)] // msg:"fr"
    pub failure_reason: String,
    #[serde(rename = "pausedReason", skip_serializing_if = "String::is_empty", default)] // msg:"pr"
    pub paused_reason: String,
}

// Go shares *batchJobInfo between goroutines; this is the same pointer in Rust.
// TODO(port): replace with Arc<Mutex<batchJobInfo>> in the compile pass.
#[derive(Clone, Copy)]
pub struct BatchJobInfoRef(pub *mut BatchJobInfo);

impl BatchJobInfoRef {
    pub fn get(&self) -> &mut BatchJobInfo {
        unsafe { &mut *self.0 }
    }
}
