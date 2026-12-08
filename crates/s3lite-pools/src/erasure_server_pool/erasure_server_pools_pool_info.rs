use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use crate::internal::config::storageclass;
use futures::future::join_all;
use crate::admin_types;
use crate::erasure_server_pool::erasure_server_pools::ErasureServerPools;
use crate::erasure_server_pool::pool_errs::PoolErrs;

impl ErasureServerPools {
// NOTE: the reference returns (PoolObjInfo, []poolErrs, error) and callers use the first two values
    // even when the error is non-nil, so the error is returned as an Option in a 3-tuple.
    pub async fn get_pool_info_existing_with_opts(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> (PoolObjInfo, Vec<PoolErrs>, Option<Error>) {
        let mut pool_obj_infos = self.pool_object_infos(ctx, bucket, object, &options).await;

        // Sort the objInfos such that we always serve latest
        // this is a defensive change to handle any duplicate
        // content that may have been created, we always serve
        // the latest object.
        pool_obj_infos.sort_by(|left, right| right.obj_info.mod_time.cmp(&left.obj_info.mod_time));

        // The last pool that was looked at and has no object.
        let mut default_pool: Option<&PoolObjInfo> = None;
        for pinfo in &pool_obj_infos {
            // skip all objects from suspended pools if asked by the
            // caller.
            if options.skip_decommissioned && self.is_suspended(pinfo.index) {
                continue;
            }
            // Skip object if it's from pools participating in a rebalance operation.
            if options.skip_rebalancing && self.is_pool_rebalancing(pinfo.index) {
                continue;
            }
            if let Some(found) = self.pool_verdict(pinfo, &pool_obj_infos, &options) {
                return found;
            }
            default_pool = Some(pinfo);
        }
        if options.replication_request && options.delete_marker && let Some(pinfo) = default_pool {
            // If the request is a delete marker replication request, return a default pool
            // in cases where the object does not exist.
            // This is to ensure that the delete marker is replicated to the destination.
            return (pinfo.clone(), Vec::new(), None);
        }
        (PoolObjInfo::default(), Vec::new(), Some(to_object_err(anyhow::Error::new(StorageError::FileNotFound), &[bucket, object])))
    }

// The state of the object version in each pool.
    pub(super) async fn pool_object_infos(&self, ctx: &Ctx, bucket: &str, object: &str, options: &ObjectOptions) -> Vec<PoolObjInfo> {
        let futs = self.server_pools.iter().enumerate().map(|(index, pool)| {
            let pool = pool.clone();
            let mut options = options.clone();
            // do not remove this check as it can lead to inconsistencies
            // for all callers of bucket replication.
            if !options.metadata_chg {
                options.version_id = String::new();
            }
            async move {
                // The reference keeps the ObjectInfo returned alongside the error: a delete marker
                // is reported as ObjectNotFound with DeleteMarker set, which callers rely on.
                let (obj_info, err) = pool.get_object_info_full(ctx, bucket, object, options).await;
                // remember the pool index, we may sort the slice original index might be lost.
                PoolObjInfo { index, obj_info, err: err.map(s3lite_errkit::Shared::new) }
            }
        });
        join_all(futs).await
    }

// What the state of the object in one pool decides: the answer of getPoolInfoExistingWithOpts, or none when the
    // next pool is to be looked at.
    pub(super) fn pool_verdict(&self, pinfo: &PoolObjInfo, pool_obj_infos: &[PoolObjInfo], options: &ObjectOptions) -> Option<(PoolObjInfo, Vec<PoolErrs>, Option<Error>)> {
        let Some(err) = &pinfo.err else {
            // found a pool
            return Some((pinfo.clone(), self.pools_with_object(pool_obj_infos, options), None));
        };

        if is_err_read_quorum(err) && !options.metadata_chg {
            // read quorum is returned when the object is visibly
            // present but its unreadable, we simply ask the writes to
            // schedule to this pool instead. If there is no quorum
            // it will fail anyways, however if there is quorum available
            // with enough disks online but sufficiently inconsistent to
            // break parity threshold, allow them to be overwritten
            // or allow new versions to be added.
            return Some((pinfo.clone(), self.pools_with_object(pool_obj_infos, options), None));
        }

        if !is_err_object_not_found(err) && !is_err_version_not_found(err) {
            return Some((pinfo.clone(), Vec::new(), Some(err.error())));
        }

        // No object exists or its a delete marker,
        // check objInfo to confirm.
        if pinfo.obj_info.delete_marker && !pinfo.obj_info.name.is_empty() {
            return Some((pinfo.clone(), Vec::new(), None));
        }
        None
    }

// return all pools with read quorum error or no error for an object with given opts.Note that this array is
    // returned in the order of recency of object ModTime.
    pub fn pools_with_object(&self, pools: &[PoolObjInfo], options: &ObjectOptions) -> Vec<PoolErrs> {
        let mut errs: Vec<PoolErrs> = Vec::new();
        for pool in pools {
            if options.skip_decommissioned && self.is_suspended(pool.index) {
                continue;
            }
            // Skip object if it's from pools participating in a rebalance operation.
            if options.skip_rebalancing && self.is_pool_rebalancing(pool.index) {
                continue;
            }
            if pool.err.as_deref().is_none_or(is_err_read_quorum) {
                errs.push(PoolErrs { err: pool.err.clone(), index: pool.index });
            }
        }
        errs
    }

pub async fn get_pool_idx_existing_with_opts(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<i32> {
        let (pinfo, _, error) = self.get_pool_info_existing_with_opts(ctx, bucket, object, options).await;
        if let Some(error) = error {
            return Err(error);
        }
        Ok(pinfo.index as i32)
    }

// getPoolIdxExistingNoLock returns the (first) found object pool index containing an object.
    // If the object exists, but the latest version is a delete marker, the index with it is still returned.
    // If the object does not exist ObjectNotFound error is returned.
    // If any other error is found, it is returned.
    // The check is skipped if there is only one pool, and 0, nil is always returned in that case.
    pub async fn get_pool_idx_existing_no_lock(&self, ctx: &Ctx, bucket: &str, object: &str) -> Result<i32> {
        self.get_pool_idx_existing_with_opts(ctx, bucket, object, ObjectOptions {
            no_lock: true,
            skip_decommissioned: true,
            skip_rebalancing: true,
            ..Default::default()
        }).await
    }

pub async fn get_pool_idx_no_lock(&self, ctx: &Ctx, bucket: &str, object: &str, size: i64) -> Result<i32> {
        match self.get_pool_idx_existing_no_lock(ctx, bucket, object).await {
            Ok(index) => Ok(index),
            Err(err) if is_err_object_not_found(&err) => {
                let index = self.get_available_pool_idx(ctx, bucket, object, size).await;
                if index < 0 {
                    return Err(to_object_err(anyhow::Error::new(StorageError::DiskFull), &[]));
                }
                Ok(index)
            }
            Err(err) => Err(err),
        }
    }

// getPoolIdx returns the found previous object and its corresponding pool idx,
    // if none are found falls back to most available space pool, this function is
    // designed to be only used by PutObject, CopyObject (newObject creation) and NewMultipartUpload.
    pub async fn get_pool_idx(&self, ctx: &Ctx, bucket: &str, object: &str, size: i64) -> Result<i32> {
        self.get_write_pool_idx(ctx, ObjectRef::new(bucket, object), size, false).await
    }

// getWritePoolIdx keeps the write-allocation policy when the caller already
    // holds the pools-layer object lock and must not reacquire a set read lock.
    pub async fn get_write_pool_idx(&self, ctx: &Ctx, object: ObjectRef<'_>, size: i64, no_lock: bool) -> Result<i32> {
        let (pinfo, _, err) = self.get_pool_info_existing_with_opts(ctx, object.bucket, object.object, ObjectOptions {
            no_lock,
            skip_decommissioned: true,
            skip_rebalancing: true,
            ..Default::default()
        }).await;

        // An object that exists is written where it is, also when its pool cannot read it for lack of quorum.
        let Some(err) = err else {
            return Ok(pinfo.index as i32);
        };
        if !is_err_object_not_found(&err) {
            return Err(err);
        }
        // will generate a temp object
        let index = self.get_available_pool_idx(ctx, object.bucket, object.object, size).await;
        if index < 0 {
            return Err(to_object_err(anyhow::Error::new(StorageError::DiskFull), &[]));
        }
        Ok(index)
    }

pub async fn shutdown(&self, ctx: &Ctx) -> Result<()> {
        let futs = self.server_pools.iter().map(|pool| pool.shutdown(ctx));
        // The sets close their drives and answer Ok on every path (ErasureObjects::shutdown, collected by
        // ErasureSets::shutdown), so no pool has a failure to log and every pool shuts down.
        join_all(futs).await;
        Ok(())
    }

// Legacy returns 'true' if distribution algo is CRCMOD
    pub fn legacy(&self) -> bool {
        self.server_pools.iter().all(|pool| pool.legacy())
    }

pub fn backend_info(&self) -> admin_types::BackendInfo {
        let mut backend = admin_types::BackendInfo::default();
        backend.type_ = admin_types::ERASURE;

        let mut sc_parity = self.deps.storage_class.snapshot().get_parity_for_sc(storageclass::STANDARD);
        if sc_parity < 0 {
            sc_parity = self.server_pools[0].default_parity_count as i32;
        }
        let rr_sc_parity = self.deps.storage_class.snapshot().get_parity_for_sc(storageclass::RRS);

        // Data blocks can vary per pool, but parity is same.
        for (index, set_drive_count) in self.set_drive_counts().into_iter().enumerate() {
            backend.standard_sc_data.push(set_drive_count - sc_parity);
            backend.rrsc_data.push(set_drive_count - rr_sc_parity);
            backend.drives_per_set.push(set_drive_count);
            backend.total_sets.push(self.server_pools[index].set_count as i32);
        }

        backend.standard_sc_parity = sc_parity;
        backend.rrsc_parity = rr_sc_parity;
        backend
    }

pub async fn local_storage_info(&self, ctx: &Ctx, metrics: bool) -> StorageInfo {
        let mut storage_info = StorageInfo::default();

        let futs = self.server_pools.iter().map(|pool| pool.local_storage_info(ctx, metrics));
        let storage_infos: Vec<StorageInfo> = join_all(futs).await;

        storage_info.backend = self.backend_info();
        for local_info in storage_infos.iter() {
            storage_info.disks.extend(local_info.disks.iter().cloned());
        }

        storage_info
    }

pub async fn storage_info(&self, ctx: &Ctx, metrics: bool) -> StorageInfo {
        self.deps.notify.notification_sys.storage_info(ctx, self, metrics).await
    }
}
