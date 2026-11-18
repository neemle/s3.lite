//! Object lock and replication state of a write: the retention / legal-hold headers against the bucket configuration and
//! the stored version (`checkPutObjectLockAllowed`), the ordering of a replicated lock against what is stored, and the
//! pending replication status stamped into the metadata.
use crate::errors::from_code;
use crate::write::Write;
use s3lite_kernel::domain::kernel::miscutil::utc_now;
use s3lite_ports::cmd::object_api_interface::GetObjectInfoFn;
use s3lite_services::cmd::{
    apply_replicated_object_lock, check_put_object_lock_allowed, must_replicate, MustReplicateOptions, ObjectLockState, replica_stored_lock,
};
use s3lite_services::internal::bucket::object::lock as objectlock;
use s3lite_services::pkg::policy;
use s3lite_time::Timestamp;
use s3lite_types::reloc::api_errors::ERR_NONE;
use s3lite_types::reloc::replication::{REPLICATION_STATUS, REPLICATION_TIMESTAMP};
use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX_LOWER;
use s3s::S3Result;
use std::collections::HashMap;

/// The lock the request asks for (retention mode and date, legal hold).
pub(crate) struct Lock {
    pub mode: objectlock::RetMode,
    pub date: objectlock::RetentionDate,
    pub hold: objectlock::ObjectLegalHold,
}

/// Validates the lock headers: the caller needs the retention / legal-hold permissions, the bucket must allow locks and the
/// stored version must not be protected.
pub(crate) async fn check(w: &Write, info: &GetObjectInfoFn, replica: bool) -> S3Result<Lock> {
    let retention = w.allowed_code(policy::PUT_OBJECT_RETENTION_ACTION).await;
    let hold = w.allowed_code(policy::PUT_OBJECT_LEGAL_HOLD_ACTION).await;
    let (mode, date, hold, err) =
        check_put_object_lock_allowed(&w.state.buckets, &w.cx.ctx, &w.head, &w.bucket, &w.key, info, retention, hold, replica).await;
    if err != ERR_NONE {
        return Err(from_code(err));
    }
    Ok(Lock { mode, date, hold })
}

/// The lock state stored on the addressed version, read when a replica rewrites an existing version (issue of stale
/// retransmits); an empty state otherwise.
pub(crate) async fn stored(w: &Write, info: &GetObjectInfoFn, wanted: bool, version: &str) -> S3Result<ObjectLockState> {
    if !wanted {
        return Ok(ObjectLockState::default());
    }
    replica_stored_lock(&w.cx.ctx, info, &w.bucket, &w.key, version).await.map_err(|e| w.fail(&e))
}

/// Puts the requested lock into the metadata (an ordinary write stamps it now, a replica write is ordered against the
/// stored state by the source timestamps).
pub(crate) fn apply(
    metadata: &mut HashMap<String, String>,
    stored: ObjectLockState,
    replica: bool,
    lock: Lock,
    source: (Timestamp, Timestamp),
) {
    let (retention_ts, hold_ts) = source;
    apply_replicated_object_lock(metadata, stored, replica, lock.mode, lock.date, lock.hold, retention_ts, hold_ts);
}

/// Stamps the pending replication status into the metadata when the replication rules select the object.
pub(crate) async fn stamp_replication(w: &Write, metadata: &mut HashMap<String, String>, mopts: MustReplicateOptions) {
    let dsc = must_replicate(w.state, &w.cx.ctx, &w.bucket, &w.key, mopts).await;
    if dsc.replicate_any() {
        let prefix = RESERVED_METADATA_PREFIX_LOWER;
        metadata.insert(format!("{prefix}{REPLICATION_TIMESTAMP}"), utc_now().to_rfc3339_nano());
        metadata.insert(format!("{prefix}{REPLICATION_STATUS}"), dsc.pending_status());
    }
}
