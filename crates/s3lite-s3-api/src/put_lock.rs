//! Object lock and replication state of a write: the retention / legal-hold headers against the bucket configuration and
//! the stored version (`checkPutObjectLockAllowed`), the ordering of a replicated lock against what is stored, and the
//! pending replication status stamped into the metadata.
use crate::errors::from_code;
use crate::write::Write;
use s3lite_kernel::domain::kernel::miscutil::UTCNow;
use s3lite_ports::cmd::object_api_interface::GetObjectInfoFn;
use s3lite_services::cmd::{
    app, applyReplicatedObjectLock, checkPutObjectLockAllowed, mustReplicate, mustReplicateOptions, objectLockState, replicaStoredLock,
};
use s3lite_services::internal::bucket::object::lock as objectlock;
use s3lite_services::pkg::policy;
use s3lite_time::Timestamp;
use s3lite_types::reloc::api_errors::ErrNone;
use s3lite_types::reloc::replication::{ReplicationStatus, ReplicationTimestamp};
use s3lite_types::reloc::reserved::ReservedMetadataPrefixLower;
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
    let retention = w.allowed_code(policy::PutObjectRetentionAction).await;
    let hold = w.allowed_code(policy::PutObjectLegalHoldAction).await;
    let (mode, date, hold, err) =
        checkPutObjectLockAllowed(&app().buckets, &w.cx.ctx, &w.shim, &w.bucket, &w.key, info, retention, hold, replica).await;
    if err != ErrNone {
        return Err(from_code(err));
    }
    Ok(Lock { mode, date, hold })
}

/// The lock state stored on the addressed version, read when a replica rewrites an existing version (issue of stale
/// retransmits); an empty state otherwise.
pub(crate) async fn stored(w: &Write, info: &GetObjectInfoFn, wanted: bool, version: &str) -> S3Result<objectLockState> {
    if !wanted {
        return Ok(objectLockState::default());
    }
    replicaStoredLock(&w.cx.ctx, info, &w.bucket, &w.key, version).await.map_err(|e| w.fail(&e))
}

/// Puts the requested lock into the metadata (an ordinary write stamps it now, a replica write is ordered against the
/// stored state by the source timestamps).
pub(crate) fn apply(
    metadata: &mut HashMap<String, String>,
    stored: objectLockState,
    replica: bool,
    lock: Lock,
    source: (Timestamp, Timestamp),
) {
    let (retention_ts, hold_ts) = source;
    applyReplicatedObjectLock(metadata, stored, replica, lock.mode, lock.date, lock.hold, retention_ts, hold_ts);
}

/// Stamps the pending replication status into the metadata when the replication rules select the object.
pub(crate) async fn stamp_replication(w: &Write, metadata: &mut HashMap<String, String>, mopts: mustReplicateOptions) {
    let dsc = mustReplicate(app(), &w.cx.ctx, &w.bucket, &w.key, mopts).await;
    if dsc.ReplicateAny() {
        let prefix = ReservedMetadataPrefixLower;
        metadata.insert(format!("{prefix}{ReplicationTimestamp}"), UTCNow().to_rfc3339_nano());
        metadata.insert(format!("{prefix}{ReplicationStatus}"), dsc.PendingStatus());
    }
}
