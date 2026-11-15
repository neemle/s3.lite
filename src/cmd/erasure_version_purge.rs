//! PORT OF go-src/cmd/erasure-version-purge.go (87 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::vendor::context::{self, Context};
use crate::vendor::errors;
use crate::internal::bucket::replication;

impl ObjectOptions {
    // isVersionPurge distinguishes physical removal from marker creation and
    // replication-state updates. Call it again after metadata callbacks, which
    // can change an ordinary deletion into a pending purge update.
    pub fn isVersionPurge(&self) -> bool {
        let o = self;
        if o.VersionID == "" || o.VersionID == nullVersionID || o.DeleteMarker
            || o.DeletePrefix || o.DataMovement || o.InclFreeVersions || o.Expiration.Expire
            || !o.Transition.isZero()
        {
            return false;
        }
        let id = match uuid::Uuid::parse_str(&o.VersionID) {
            Ok(id) if !id.is_nil() => id,
            _ => return false,
        };
        let purge = o.VersionPurgeStatus();
        if purge == *replication::VersionPurgeComplete {
            return true;
        }
        if !purge.Empty() || o.DeleteReplication.VersionPurgeStatusInternal != "" {
            return false;
        }
        let status = o.DeleteMarkerReplicationStatus().clone();
        (status.Empty() && o.DeleteReplication.ReplicationStatusInternal == "")
            || (status == *replication::Replica && o.ReplicationRequest.clone())
    }
}

impl erasureObjects {
    // confirmVersionAbsent is a read-only proof for an already-missing purge.
    // Read quorum (or a synthesized NotFound) cannot acknowledge a write. Do not
    // delete here: unreadable minority copies may carry retention we cannot check.
    // The caller holds the object lock. This function never heals or enqueues work.
    pub async fn confirmVersionAbsent(&self, ctx: &Context, bucket: &str, object: &str, versionID: &str) -> (bool, Option<Error>) {
        let er = self;
        let disks = er.getDisks();
        let (_, errs) = readAllFileInfo(ctx, &disks, "", bucket, object, versionID, false, false).await;
        let mut absent = 0;
        for err in &errs {
            if let Some(err) = err {
                if s3lite_errkit::has(err, &StorageError::FileNotFound) || s3lite_errkit::has(err, &StorageError::FileVersionNotFound) {
                    absent += 1;
                }
            }
        }
        if absent < disks.len() / 2 + 1 {
            return (false, Some(InsufficientWriteQuorum::default().into()));
        }
        (absent == disks.len(), None)
    }

    // checkPurgeAbsent schedules recovery explicitly, outside the read-only proof.
    pub async fn checkPurgeAbsent(&self, ctx: &Context, bucket: &str, object: &str, versionID: &str) -> Result<()> {
        let er = self;
        let (allAbsent, err) = er.confirmVersionAbsent(ctx, bucket, object, versionID).await;
        if !allAbsent {
            er.addPartial(bucket, object, versionID);
        }
        match err {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }
}

impl erasureServerPools {
    pub async fn checkPurgeAbsent(&self, ctx: &Context, bucket: &str, object: &str, versionID: &str) -> Result<()> {
        let z = self;
        for pool in &z.serverPools {
            pool.getHashedSet(object).checkPurgeAbsent(ctx, bucket, object, versionID).await?;
        }
        Ok(())
    }
}

impl TransitionOptions {
    // isZero is Go's `Transition == TransitionOptions{}`.
    pub fn isZero(&self) -> bool {
        self.Status.is_empty()
            && self.Tier.is_empty()
            && self.ETag.is_empty()
            && self.RestoreRequest.is_none()
            && msgp::timeIsGoZero(&self.RestoreExpiry)
            && !self.ExpireRestored
            && self.attempt.is_none()
            && self.owner.is_none()
            && self.restoreDate.is_empty()
    }
}
