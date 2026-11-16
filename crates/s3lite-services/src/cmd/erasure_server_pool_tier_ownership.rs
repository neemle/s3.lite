//! PORT OF go-src/cmd/erasure-server-pool-tier-ownership.go (210 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use std::sync::LazyLock;
use s3lite_ctx::Ctx;

// tierRemoteTuple is the complete identity of an object in a remote tier.
// The tier name is part of the identity: configuring a new backend under a
// different name must not make an old free record point at it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct tierRemoteTuple {
    pub Tier: String,
    pub Object: String,
    pub VersionID: String,
}

impl tierRemoteTuple {
    pub fn equal(&self, other: &tierRemoteTuple) -> bool {
        self == other
    }
}

// tierFreeRecord retains the exact drive and free record that owns a remote
// tuple. Cleanup must not delete the same version ID on another drive where
// it may name a different tuple.
#[derive(Clone)]
pub struct tierFreeRecord {
    pub disk: Arc<dyn StorageAPI>,
    pub info: FileInfo,
    pub Tuple: tierRemoteTuple,
}

#[derive(Default)]
pub struct tierHistory {
    pub liveTuples: Vec<tierRemoteTuple>,
    pub free: Vec<tierFreeRecord>,
}

pub fn tierOwnershipUnavailable(bucket: &str, object: &str, err: Error) -> Error {
    // TODO(port): Go wraps both errTierOwnershipUnavailable and InsufficientReadQuorum with %w
    anyhow!(
        "{} for {}/{}: {}: {}",
        TierOwnershipError::TierOwnershipUnavailable,
        bucket,
        decodeDirObject(object),
        err,
        InsufficientReadQuorum {
            Bucket: bucket.to_string(),
            Object: decodeDirObject(object),
            Err: Some(anyhow::Error::new(ErasureError::ReadQuorum)),
            Type: RQInconsistentMeta,
        }
    )
}

impl erasureServerPools {
    // tierOwnership reads every drive in every pool and retains the transition
    // evidence of every metadata revision. It deliberately does not use
    // objectVersions or lifecycleEventsAllPools: those APIs merge duplicate
    // versions and omit free versions, which is correct for reads but unsafe for
    // deleting a remote tuple.
    //
    // The caller must hold the encoded object's writer lock. A matching live
    // reference or an unreadable drive prevents remote deletion. Matching free
    // records are returned so the caller can remove only the records that name
    // this exact remote tuple.
    pub async fn tierOwnership(&self, ctx: &Ctx, bucket: &str, object: &str, tuple: tierRemoteTuple) -> Result<(bool, Vec<tierFreeRecord>)> {
        let mut live = false;
        let mut free: Vec<tierFreeRecord> = Vec::new();
        let history = self.readTierHistory(ctx, bucket, object).await?;
        for record in &history.free {
            if record.Tuple.equal(&tuple) {
                free.push(record.clone());
            }
        }
        for liveTuple in &history.liveTuples {
            // Incomplete transition fields cannot prove that this is a different
            // remote object. Keep the cleanup record until they are resolved.
            if (liveTuple.Tier == "" || liveTuple.Tier == tuple.Tier)
                && (liveTuple.Object == "" || liveTuple.Object == tuple.Object)
                && (liveTuple.VersionID == "" || tuple.VersionID == "" || liveTuple.VersionID == tuple.VersionID)
            {
                live = true;
                break;
            }
        }
        Ok((live, free))
    }

    // readTierHistory is the full per-drive metadata scan used by both remote
    // cleanup and delete-all. It keeps every live tuple so a hidden older version
    // or a minority-drive revision cannot be discarded by a winner merge.
    pub async fn readTierHistory(&self, ctx: &Ctx, bucket: &str, object: &str) -> Result<tierHistory> {
        let mut history = tierHistory::default();
        if self.serverPools.len() == 0 {
            return Err(tierOwnershipUnavailable(bucket, object, anyhow::Error::new(TierOwnershipError::TierOwnershipUnavailable)));
        }

        for p in self.serverPools.iter() {
            let set = p.getHashedSet(object);
            let disks = set.getDisks().clone();
            if disks.len() == 0 {
                return Err(tierOwnershipUnavailable(bucket, object, anyhow::Error::new(TierOwnershipError::TierOwnershipUnavailable)));
            }
            let (raws, errs) = readAllRawFileInfo(&disks, bucket, object, false).await;
            if ctx.is_cancelled() {
                return Err(anyhow!("context canceled"));
            }
            for drive in 0..disks.len() {
                let err = &errs[drive];
                match err {
                    None => {}
                    Some(err) if s3lite_errkit::has(err, &StorageError::FileNotFound) || s3lite_errkit::has(err, &StorageError::VolumeNotFound) => {
                        continue;
                    }
                    Some(err) => {
                        return Err(tierOwnershipUnavailable(bucket, object, OwnedErr(&err)));
                    }
                }

                let mut xl = xlMetaV2::default();
                if let Err(err) = xl.LoadOrConvert(raws[drive].Buf.as_deref().unwrap_or_default()) {
                    return Err(tierOwnershipUnavailable(bucket, object, err));
                }
                let versions = match xl.ListVersions(bucket, object, false) {
                    Ok(v) => v,
                    Err(err) => return Err(tierOwnershipUnavailable(bucket, object, err)),
                };
                for fi in versions {
                    let got = tierRemoteTuple {
                        Tier: fi.TransitionTier.clone(),
                        Object: fi.TransitionedObjName.clone(),
                        VersionID: fi.TransitionVersionID.clone(),
                    };
                    if fi.TierFreeVersion() {
                        history.free.push(tierFreeRecord {
                            disk: disks[drive].clone().unwrap(),
                            info: fi.clone(),
                            Tuple: got,
                        });
                        continue;
                    }
                    if tierRefusesDeleteAll(false, &fi.TransitionStatus, &fi.TransitionTier, &fi.TransitionedObjName) {
                        history.liveTuples.push(got);
                    }
                }
            }
        }
        Ok(history)
    }

    // deleteTierTuple performs the only safe remote-tier cleanup sequence. The
    // object lock covers the fresh ownership read, the remote delete and local
    // free-record cleanup. A failed remote delete leaves every matching record as
    // the durable retry point. A remote not-found is successful and still allows
    // record cleanup.
    pub async fn deleteTierTuple(&self, ctx: &Ctx, bucket: &str, object: &str, tuple: tierRemoteTuple) -> Result<()> {
        let object = encodeDirObject(object);
        let lk = self.NewObjectNSLock(bucket, &object);
        let lkctx = lk.GetLock(ctx, &self.deps.delete_operation_timeout).await?;
        let ctx = lkctx.Context();
        let res = self.deleteTierTupleLocked(&ctx, bucket, &object, tuple).await;
        lk.Unlock(lkctx); // defer lk.Unlock(lkctx)
        res
    }

    // deleteTierTupleLocked is the same sequence for callers that already hold
    // the object's writer lock, such as a delete-all purge.
    pub async fn deleteTierTupleLocked(&self, ctx: &Ctx, bucket: &str, object: &str, tuple: tierRemoteTuple) -> Result<()> {
        let (live, records) = self.tierOwnership(ctx, bucket, object, tuple.clone()).await?;
        if live {
            return Err(anyhow::Error::new(TierOwnershipError::TierStillReferenced));
        }
        if records.len() == 0 {
            // An old queued sweeper is not evidence of ownership. In particular,
            // it must not delete a remote object after the free record is gone.
            return Ok(());
        }
        if tuple.Tier == "" || tuple.Object == "" {
            return Err(tierOwnershipUnavailable(bucket, object, anyhow::Error::new(TierOwnershipError::TierOwnershipUnavailable)));
        }
        deleteTierRemote(self.deps.tiers, ctx, tuple.clone()).await?;

        // Only the captured drives may lose these records. The storage operation
        // also checks the free marker and tuple, so a stale cleanup cannot remove
        // a different revision with the same local version ID.
        for record in &records {
            let mut fi = FileInfo {
                VersionID: record.info.VersionID.clone(),
                TransitionTier: tuple.Tier.clone(),
                TransitionedObjName: tuple.Object.clone(),
                TransitionVersionID: tuple.VersionID.clone(),
                ..Default::default()
            };
            fi.SetTierFreeVersion();
            let err = record.disk.DeleteVersion(ctx, StoragePath::new(bucket.to_string(), object.to_string()), fi, DeleteVersionOpts { forceDelMarker: false, opts: DeleteOptions::default() }).await;
            if let Err(err) = err {
                if !s3lite_errkit::has(&err, &StorageError::FileNotFound) && !s3lite_errkit::has(&err, &StorageError::FileVersionNotFound) {
                    return Err(err);
                }
            }
        }
        Ok(())
    }
}

pub async fn deleteTierRemote(tiers: &TiersState, ctx: &Ctx, tuple: tierRemoteTuple) -> Result<()> {
    let err = deleteObjectFromRemoteTier(tiers, ctx, &tuple.Object, &tuple.VersionID, &tuple.Tier).await;
    match err {
        Ok(()) => Ok(()),
        Err(err) if isErrObjectNotFound(&err) || isErrVersionNotFound(&err) => Ok(()),
        Err(err) => Err(err),
    }
}

// Tier ownership failures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum TierOwnershipError {
    #[error("tier ownership history is unavailable")]
    TierOwnershipUnavailable,
    #[error("remote tier object still has a live reference")]
    TierStillReferenced,
}
