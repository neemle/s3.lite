//! PORT OF go-src/cmd/erasure-server-pool-tier-ownership.go (210 lines)
#![warn(unused_must_use)]
use anyhow::{Result, anyhow};
use crate::erasure_server_pool::ErasureServerPools;
use s3lite_config::internal::config::drive;
use s3lite_kernel::domain::kernel::objnames::{decode_dir_object, encode_dir_object};
use s3lite_objects::erasure_object::read_all_raw_file_info;
use s3lite_ports::hubs::iam::records;
use s3lite_ports::ports::locking::{NetLocker, RWLocker};
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::{DeleteVersionOpts, StorageAPI, StoragePath};
use s3lite_service_core::cmd::tiers;
use s3lite_service_core::cmd::hub_ports::delete_object_from_remote_tier;
use s3lite_service_core::cmd::pools_types::{TierOwnershipError, TierRemoteTuple};
use s3lite_sets::erasure_sets::ErasureSets;
use s3lite_types::cmd::{
    DeleteOptions, FileInfo, InsufficientReadQuorum, RQ_INCONSISTENT_META, XlMetaV2,
    is_err_object_not_found, is_err_version_not_found,
};
use s3lite_types::cmd::erasure_metadata_impls::tier_refuses_delete_all;
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_types::domain::types::erasure_errors::ErasureError;
use s3lite_types::prelude::Error;
use s3lite_xl_storage::cmd::disk;
use std::sync::Arc;
use base64::Engine as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_erasure::prelude::Type as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_metacache::prelude::Type as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_ports::prelude::Type as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_service_core::cmd::Type as _;
use s3lite_service_core::internal::logger::ReqInfoPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::Store as _;
use s3lite_service_core::prelude::Type as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_types::prelude::Type as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_xl_storage::prelude::Type as _;
use s3lite_ctx::Ctx;

// tierFreeRecord retains the exact drive and free record that owns a remote
// tuple. Cleanup must not delete the same version ID on another drive where
// it may name a different tuple.
#[derive(Clone)]
pub struct TierFreeRecord {
    pub disk: Arc<dyn StorageAPI>,
    pub info: FileInfo,
    pub tuple: TierRemoteTuple,
}

#[derive(Default)]
pub struct TierHistory {
    pub live_tuples: Vec<TierRemoteTuple>,
    pub free: Vec<TierFreeRecord>,
}

pub fn tier_ownership_unavailable(bucket: &str, object: &str, err: Error) -> Error {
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

// TierHistoryScan reads the tier evidence of one object from the drives of the pools, one pool at a time.
struct TierHistoryScan<'a> {
    ctx: &'a Ctx,
    bucket: &'a str,
    object: &'a str,
    history: TierHistory,
}

impl TierHistoryScan<'_> {
    fn unavailable(&self, err: Error) -> Error {
        tier_ownership_unavailable(self.bucket, self.object, err)
    }

    fn unavailable_error(&self) -> Error {
        self.unavailable(anyhow::Error::new(TierOwnershipError::TierOwnershipUnavailable))
    }

    async fn read_pool(&mut self, pool: &ErasureSets) -> Result<()> {
        let disks = pool.get_hashed_set(self.object).get_disks();
        if disks.is_empty() {
            return Err(self.unavailable_error());
        }
        let (raws, errs) = read_all_raw_file_info(&disks, self.bucket, self.object, false).await;
        if self.ctx.is_cancelled() {
            return Err(anyhow!("context canceled"));
        }
        for (drive, err) in errs.into_iter().enumerate() {
            if let Some(err) = err {
                self.tolerate_absence(err)?;
                continue;
            }
            let versions = self.list_drive_versions(raws[drive].buf.as_deref().unwrap_or_default())?;
            self.record_versions(disks[drive].as_ref().unwrap(), versions);
        }
        Ok(())
    }

    // A drive that does not hold the object has no tier evidence; any other failure makes the history unavailable.
    fn tolerate_absence(&self, err: Error) -> Result<()> {
        if s3lite_errkit::has(&err, &StorageError::FileNotFound) || s3lite_errkit::has(&err, &StorageError::VolumeNotFound) {
            return Ok(());
        }
        Err(self.unavailable(err))
    }

    fn list_drive_versions(&self, buf: &[u8]) -> Result<Vec<FileInfo>> {
        let mut xl_meta = XlMetaV2::default();
        xl_meta.load_or_convert(buf).map_err(|err| self.unavailable(err))?;
        xl_meta.list_versions(self.bucket, self.object, false).map_err(|err| self.unavailable(err))
    }

    fn record_versions(&mut self, disk: &Arc<dyn StorageAPI>, versions: Vec<FileInfo>) {
        for file_info in versions {
            let tuple = TierRemoteTuple {
                tier: file_info.transition_tier.clone(),
                object: file_info.transitioned_obj_name.clone(),
                version_id: file_info.transition_version_id.clone(),
            };
            if file_info.tier_free_version() {
                self.history.free.push(TierFreeRecord { disk: disk.clone(), info: file_info, tuple });
            } else if tier_refuses_delete_all(false, &file_info.transition_status, &file_info.transition_tier, &file_info.transitioned_obj_name) {
                self.history.live_tuples.push(tuple);
            }
        }
    }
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
    pub async fn tier_ownership(&self, ctx: &Ctx, bucket: &str, object: &str, tuple: TierRemoteTuple) -> Result<(bool, Vec<TierFreeRecord>)> {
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
    pub async fn read_tier_history(&self, ctx: &Ctx, bucket: &str, object: &str) -> Result<TierHistory> {
        let mut scan = TierHistoryScan { ctx, bucket, object, history: TierHistory::default() };
        if self.server_pools.is_empty() {
            return Err(scan.unavailable_error());
        }
        for pool in &self.server_pools {
            scan.read_pool(pool).await?;
        }
        Ok(scan.history)
    }

    // deleteTierTuple performs the only safe remote-tier cleanup sequence. The
    // object lock covers the fresh ownership read, the remote delete and local
    // free-record cleanup. A failed remote delete leaves every matching record as
    // the durable retry point. A remote not-found is successful and still allows
    // record cleanup.
    pub async fn delete_tier_tuple(&self, ctx: &Ctx, bucket: &str, object: &str, tuple: TierRemoteTuple) -> Result<()> {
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
    pub async fn delete_tier_tuple_locked(&self, ctx: &Ctx, bucket: &str, object: &str, tuple: TierRemoteTuple) -> Result<()> {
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

pub async fn delete_tier_remote(tiers: &TiersState, ctx: &Ctx, tuple: TierRemoteTuple) -> Result<()> {
    let error = delete_object_from_remote_tier(tiers, ctx, &tuple.object, &tuple.version_id, &tuple.tier).await;
    match error {
        Ok(()) => Ok(()),
        Err(error) if is_err_object_not_found(&error) || is_err_version_not_found(&error) => Ok(()),
        Err(error) => Err(error),
    }
}

