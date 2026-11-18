//! PORT OF go-src/cmd/erasure-server-pool-tier-ownership.go (210 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;

// tierRemoteTuple is the complete identity of an object in a remote tier.
// The tier name is part of the identity: configuring a new backend under a
// different name must not make an old free record point at it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct TierRemoteTuple {
    pub tier: String,
    pub object: String,
    pub version_id: String,
}

impl TierRemoteTuple {
    pub fn equal(&self, other: &TierRemoteTuple) -> bool {
        self == other
    }
}

// tierFreeRecord retains the exact drive and free record that owns a remote
// tuple. Cleanup must not delete the same version ID on another drive where
// it may name a different tuple.
#[derive(Clone)]
pub(crate) struct TierFreeRecord {
    pub disk: Arc<dyn StorageAPI>,
    pub info: FileInfo,
    pub tuple: TierRemoteTuple,
}

#[derive(Default)]
pub(crate) struct TierHistory {
    pub live_tuples: Vec<TierRemoteTuple>,
    pub free: Vec<TierFreeRecord>,
}

pub(crate) fn tier_ownership_unavailable(bucket: &str, object: &str, err: Error) -> Error {
    // TODO(port): Go wraps both errTierOwnershipUnavailable and InsufficientReadQuorum with %w
    anyhow!(
        "{} for {}/{}: {}: {}",
        TierOwnershipError::TierOwnershipUnavailable,
        bucket,
        decode_dir_object(object),
        err,
        InsufficientReadQuorum {
            bucket: bucket.to_string(),
            object: decode_dir_object(object),
            err: Some(anyhow::Error::new(ErasureError::ReadQuorum).into()),
            type_: RQ_INCONSISTENT_META,
        }
    )
}

impl ErasureServerPools {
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
    pub(crate) async fn tier_ownership(&self, ctx: &Ctx, bucket: &str, object: &str, tuple: TierRemoteTuple) -> Result<(bool, Vec<TierFreeRecord>)> {
        let mut live = false;
        let mut free: Vec<TierFreeRecord> = Vec::new();
        let history = self.read_tier_history(ctx, bucket, object).await?;
        for record in &history.free {
            if record.tuple.equal(&tuple) {
                free.push(record.clone());
            }
        }
        for live_tuple in &history.live_tuples {
            // Incomplete transition fields cannot prove that this is a different
            // remote object. Keep the cleanup record until they are resolved.
            if (live_tuple.tier.is_empty() || live_tuple.tier == tuple.tier)
                && (live_tuple.object.is_empty() || live_tuple.object == tuple.object)
                && (live_tuple.version_id.is_empty() || tuple.version_id.is_empty() || live_tuple.version_id == tuple.version_id)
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
    pub(crate) async fn read_tier_history(&self, ctx: &Ctx, bucket: &str, object: &str) -> Result<TierHistory> {
        let mut history = TierHistory::default();
        if self.server_pools.is_empty() {
            return Err(tier_ownership_unavailable(bucket, object, anyhow::Error::new(TierOwnershipError::TierOwnershipUnavailable)));
        }

        for p in self.server_pools.iter() {
            let set = p.get_hashed_set(object);
            let disks = set.get_disks().clone();
            if disks.is_empty() {
                return Err(tier_ownership_unavailable(bucket, object, anyhow::Error::new(TierOwnershipError::TierOwnershipUnavailable)));
            }
            let (raws, mut errs) = read_all_raw_file_info(&disks, bucket, object, false).await;
            if ctx.is_cancelled() {
                return Err(anyhow!("context canceled"));
            }
            for drive in 0..disks.len() {
                match errs[drive].take() {
                    None => {}
                    Some(err) if s3lite_errkit::has(&err, &StorageError::FileNotFound) || s3lite_errkit::has(&err, &StorageError::VolumeNotFound) => {
                        continue;
                    }
                    Some(err) => {
                        return Err(tier_ownership_unavailable(bucket, object, err));
                    }
                }

                let mut xl = XlMetaV2::default();
                if let Err(err) = xl.load_or_convert(raws[drive].buf.as_deref().unwrap_or_default()) {
                    return Err(tier_ownership_unavailable(bucket, object, err));
                }
                let versions = match xl.list_versions(bucket, object, false) {
                    Ok(v) => v,
                    Err(err) => return Err(tier_ownership_unavailable(bucket, object, err)),
                };
                for file_info in versions {
                    let got = TierRemoteTuple {
                        tier: file_info.transition_tier.clone(),
                        object: file_info.transitioned_obj_name.clone(),
                        version_id: file_info.transition_version_id.clone(),
                    };
                    if file_info.tier_free_version() {
                        history.free.push(TierFreeRecord {
                            disk: disks[drive].clone().unwrap(),
                            info: file_info,
                            tuple: got,
                        });
                        continue;
                    }
                    if tier_refuses_delete_all(false, &file_info.transition_status, &file_info.transition_tier, &file_info.transitioned_obj_name) {
                        history.live_tuples.push(got);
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
    pub(crate) async fn delete_tier_tuple(&self, ctx: &Ctx, bucket: &str, object: &str, tuple: TierRemoteTuple) -> Result<()> {
        let object = encode_dir_object(object);
        let lk = self.new_object_ns_lock(bucket, &object);
        let lkctx = lk.get_lock(ctx, &self.deps.delete_operation_timeout).await?;
        let ctx = lkctx.context();
        let res = self.delete_tier_tuple_locked(&ctx, bucket, &object, tuple).await;
        lk.unlock_exclusive(lkctx); // defer lk.Unlock(lkctx)
        res
    }

    // deleteTierTupleLocked is the same sequence for callers that already hold
    // the object's writer lock, such as a delete-all purge.
    pub(crate) async fn delete_tier_tuple_locked(&self, ctx: &Ctx, bucket: &str, object: &str, tuple: TierRemoteTuple) -> Result<()> {
        let (live, records) = self.tier_ownership(ctx, bucket, object, tuple.clone()).await?;
        if live {
            return Err(anyhow::Error::new(TierOwnershipError::TierStillReferenced));
        }
        if records.is_empty() {
            // An old queued sweeper is not evidence of ownership. In particular,
            // it must not delete a remote object after the free record is gone.
            return Ok(());
        }
        if tuple.tier.is_empty() || tuple.object.is_empty() {
            return Err(tier_ownership_unavailable(bucket, object, anyhow::Error::new(TierOwnershipError::TierOwnershipUnavailable)));
        }
        delete_tier_remote(self.deps.tiers, ctx, tuple.clone()).await?;

        // Only the captured drives may lose these records. The storage operation
        // also checks the free marker and tuple, so a stale cleanup cannot remove
        // a different revision with the same local version ID.
        for record in &records {
            let mut file_info = FileInfo {
                version_id: record.info.version_id.clone(),
                transition_tier: tuple.tier.clone(),
                transitioned_obj_name: tuple.object.clone(),
                transition_version_id: tuple.version_id.clone(),
                ..Default::default()
            };
            file_info.set_tier_free_version();
            let err = record.disk.delete_version(ctx, StoragePath::new(bucket.to_string(), object.to_string()), file_info, DeleteVersionOpts { force_del_marker: false, opts: DeleteOptions::default() }).await;
            if let Err(err) = err
                && !s3lite_errkit::has(&err, &StorageError::FileNotFound) && !s3lite_errkit::has(&err, &StorageError::FileVersionNotFound) {
                    return Err(err);
                }
        }
        Ok(())
    }
}

pub(crate) async fn delete_tier_remote(tiers: &TiersState, ctx: &Ctx, tuple: TierRemoteTuple) -> Result<()> {
    let error = delete_object_from_remote_tier(tiers, ctx, &tuple.object, &tuple.version_id, &tuple.tier).await;
    match error {
        Ok(()) => Ok(()),
        Err(error) if is_err_object_not_found(&error) || is_err_version_not_found(&error) => Ok(()),
        Err(error) => Err(error),
    }
}

// Tier ownership failures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub(crate) enum TierOwnershipError {
    #[error("tier ownership history is unavailable")]
    TierOwnershipUnavailable,
    #[error("remote tier object still has a live reference")]
    TierStillReferenced,
}
