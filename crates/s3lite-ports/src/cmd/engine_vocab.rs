//! Vocabulary types that the `ObjectLayer` / `StorageAPI` ports name but that used to sit in engine stems of the root
//! crate: the restore owner and request status (`restoreRequest`), the purge-of-all-versions match and result
//! (`ObjectOptions::DeleteAllLatest` / `DeleteAllResult`), the replica content guard, the object-metadata encrypt hook and
//! the Object Lock state of a stored version. Only the data and pure helpers moved; the logic that works on them
//! (erasure, replication, bucket object lock) stays in the root crate and finds these through the old stems, which
//! re-export them.
#![warn(unused_must_use)]
use s3lite_time::Timestamp;
use s3lite_types::cmd::{FileInfo, ObjectInfo};
use s3lite_types::cmd::restore_attempt::RestoreAttempt;
use s3lite_types::prelude::Result;
use s3lite_types::reloc::locking::LockContext;
use s3lite_types::reloc::readers::GetObjectReader;
use s3lite_types::reloc::xl_consts::NULL_VERSION_ID;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use crate::ports::locking::RWLocker;
use s3lite_ctx::Ctx;
use futures::future::BoxFuture;

// restoreOwner is the restore lock R of one version, held by a POST that
// registers an attempt and then by the worker that runs it. ctx ends when the
// lock is released or when its holder learns that it lost it.
pub struct RestoreOwner {
    pub lk: Arc<dyn RWLocker>,
    pub lkctx: LockContext,
    pub ctx: Ctx,
    pub cancel: Ctx,
    // released is the explicit state of the release: false until an Unlock returned. A parking_lot mutex is never
    // poisoned, so an Unlock that panicked leaves the state at false and the next release tries again.
    released: parking_lot::Mutex<bool>,
}

impl RestoreOwner {
    pub fn new(lk: Arc<dyn RWLocker>, lkctx: LockContext, ctx: Ctx, cancel: Ctx) -> Self {
        RestoreOwner { lk, lkctx, ctx, cancel, released: parking_lot::Mutex::new(false) }
    }

    // release unlocks R once. It is a no-op on a nil owner (callers check Option). Once an Unlock has returned, later
    // calls do nothing; if the Unlock panicked, the panic reaches the caller and a later call retries the Unlock.
    pub fn release(&self) {
        let mut released = self.released.lock();
        if *released {
            return;
        }
        self.cancel.cancel();
        self.lk.unlock_exclusive(self.lkctx.clone());
        *released = true;
    }
}

// restoreRequestStatus is what a POST restore recorded on its version.
#[derive(Default)]
pub struct RestoreRequestStatus {
    pub obj_info: ObjectInfo,
    // attempt is the restore that must rehydrate the version; nil when a
    // restored copy was still there and its expiry was renewed.
    pub attempt: Option<RestoreAttempt>,
    // owner is the restore lock of the version, held for attempt. The
    // caller hands it to the worker that runs attempt, or releases it.
    pub owner: Option<Arc<RestoreOwner>>,
    // date is the request date recorded with attempt.
    pub date: String,
}

// deleteAllMatch identifies the latest version that a batch expiry matched.
#[derive(Clone, Default)]
pub struct DeleteAllMatch {
    pub version_id: String,
    pub mod_time: Timestamp,
}

impl DeleteAllMatch {
    // matches reports whether fi is the version m identifies.
    pub fn matches(&self, file_info: &FileInfo) -> bool {
        delete_all_version_id(&self.version_id) == delete_all_version_id(&file_info.version_id) && self.mod_time == file_info.mod_time
    }
}

// deleteAllResult is what a purge of all versions confirmed.
#[derive(Clone, Default)]
pub struct DeleteAllResult {
    // Latest is the latest version the purge approved.
    pub latest: ObjectInfo,
    // Removed counts the versions, delete markers included, that are gone
    // from every pool, Markers the delete markers among them. Free versions
    // and further copies of a version do not count.
    pub removed: usize,
    pub markers: usize,
    // Started: the purge began to delete. A failure after that can have
    // removed copies that Removed does not count.
    pub started: bool,
    // Complete: every approved version is gone, the latest included.
    pub complete: bool,
}

// deleteAllVersionID returns versionID, "null" for the null version.
pub fn delete_all_version_id(version_id: &str) -> String {
    if version_id == "" {
        return NULL_VERSION_ID.to_string();
    }
    version_id.to_string()
}

// func() (*GetObjectReader, error)
pub type ReplicaContentOpenFn = Arc<dyn Fn() -> BoxFuture<'static, Result<GetObjectReader>> + Send + Sync>;

// type replicaContentGuardFn func(context.Context, string, string, ObjectInfo, func() (*GetObjectReader, error)) error
pub type ReplicaContentGuardFn = Arc<dyn Fn(Ctx, String, String, ObjectInfo, ReplicaContentOpenFn) -> BoxFuture<'static, Result<()>> + Send + Sync>;

pub type ObjectMetaEncryptFn = Arc<dyn Fn(&str, &[u8]) -> Vec<u8> + Send + Sync>;

// objectLockState is the Object Lock metadata of a stored object version
// together with the replication timestamps that order updates to it.
#[derive(Default, Clone)]
pub struct ObjectLockState {
    pub mode: String,
    pub retain_until: String,
    pub retention_timestamp: String,
    pub legal_hold: String,
    pub legal_hold_timestamp: String,
}

/// SRBucketDeleteOp - type of delete op
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SRBucketDeleteOp(pub std::borrow::Cow<'static, str>);

impl Default for SRBucketDeleteOp {
    fn default() -> Self {
        SRBucketDeleteOp(std::borrow::Cow::Borrowed(""))
    }
}

// MarkDelete creates .minio.sys/buckets/.deleted/<bucket> vol entry to hold onto deleted bucket's state
// until peers are synced in site replication setup.
pub const MARK_DELETE: SRBucketDeleteOp = SRBucketDeleteOp(std::borrow::Cow::Borrowed("MarkDelete"));

/// Purge deletes the .minio.sys/buckets/.deleted/<bucket> vol entry
pub const PURGE: SRBucketDeleteOp = SRBucketDeleteOp(std::borrow::Cow::Borrowed("Purge"));

/// NoOp no action needed
pub const NO_OP: SRBucketDeleteOp = SRBucketDeleteOp(std::borrow::Cow::Borrowed("NoOp"));

impl SRBucketDeleteOp {
    /// Empty returns true if this Op is not set
    pub fn empty(&self) -> bool {
        &*self.0 == "" || &*self.0 == &*NO_OP.0
    }
}
