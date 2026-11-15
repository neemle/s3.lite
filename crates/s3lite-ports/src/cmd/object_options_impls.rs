//! Inherent impl blocks of `ObjectOptions` / `TransitionOptions` that sat in engine stems of the root crate. Rust only
//! allows inherent impls in the crate of the type, so they follow the type into this crate (pure predicates over the
//! options, no engine state).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::internal::bucket::replication;
use s3lite_gostd::vendor::msgp;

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

impl ObjectOptions {
    // deleteAllInvalid returns why opts cannot ask for a purge of all versions.
    // The purge is approved either as an ILM expiry or by a batch match, which
    // also authorizes the versions it deletes, and it only deletes: it never
    // creates a marker, addresses a single version, moves data or deletes a
    // prefix.
    pub fn deleteAllInvalid(&self) -> Result<()> {
        let opts = self;
        if !opts.DeleteAllVersions {
            return Err(anyhow!("only a purge of all versions authorizes the versions it deletes"));
        } else if opts.DeletePrefix || opts.DeletePrefixObject {
            return Err(anyhow!("a purge of all versions is not a prefix delete"));
        } else if opts.VersionID != "" {
            return Err(anyhow!("a purge of all versions addresses no single version"));
        } else if opts.DataMovement {
            return Err(anyhow!("a purge of all versions moves no data"));
        } else if opts.DeleteMarker || opts.Versioned || opts.VersionSuspended {
            return Err(anyhow!("a purge of all versions creates no delete marker"));
        } else if opts.ReplicationRequest || opts.InclFreeVersions || !opts.Transition.isZero() ||
            opts.CheckPrecondFn.is_some() || opts.EvalMetadataFn.is_some() || opts.EvalRetentionBypassFn.is_some() ||
            opts.Expiration.CheckedAllPools {
            return Err(anyhow!("a purge of all versions takes no options of other deletes"));
        } else if opts.Expiration.Expire == opts.DeleteAllLatest.is_some() {
            return Err(anyhow!("a purge of all versions needs exactly one approval"));
        } else if opts.DeleteAllLatest.is_some() != opts.deleteAllAuthorize.is_some() {
            return Err(anyhow!("a batch purge of all versions, and only it, authorizes the versions it deletes"));
        }
        Ok(())
    }
}
