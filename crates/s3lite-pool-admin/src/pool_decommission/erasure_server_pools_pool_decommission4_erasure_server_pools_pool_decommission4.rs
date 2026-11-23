use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use crate::internal::logger;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_rt::supervisor::spawn_supervised;
use crate::pool_decommission::decom_metrics::DecomMetrics;
use crate::pool_decommission::first_failure::FirstFailure;
use crate::pool_decommission::erasure_server_pools_pool_decommission4::ErasureServerPoolsPoolDecommission4;

impl ErasureServerPoolsPoolDecommission4 for ErasureServerPools {
    // decommissionInBackground decommissions the pending buckets of pool idx. A
    // bucket that cannot be finished stays queued and does not stop the others:
    // the first such error is returned after the last bucket, so the
    // decommission fails and a retry resumes with what is left. A canceled
    // context returns at once.
    async fn decommission_in_background(&self, ctx: &Ctx, index: usize) -> Result<()> {
        if let Some(err) = context_error(ctx) {
            return Err(err);
        }
        let pending = {
            let _guard = self.pool_meta_mutex.read().await;
            self.pool_meta.read().pending_buckets(index)
        };

        let mut first_failure = FirstFailure::default();
        for bucket in &pending {
            if let Some(err) = self.decommission_bucket(ctx, index, bucket).await? {
                first_failure.record(ctx, bucket, err);
            }
        }
        if let Some(err) = context_error(ctx) {
            return Err(err);
        }
        first_failure.0.map_or(Ok(()), Err)
    }

    // Decommissions one bucket. Its failure is returned as a value, a canceled context as an error.
    async fn decommission_bucket(&self, ctx: &Ctx, index: usize, bucket: &DecomBucketInfo) -> Result<Option<Error>> {
        let is_decommissioned = {
            let _guard = self.pool_meta_mutex.read().await;
            self.pool_meta.read().is_bucket_decommissioned(index, &bucket.string())
        };
        if is_decommissioned {
            self.retire_bucket(ctx, index, bucket).await;
            return Ok(None);
        }
        let stop_fn = DecomMetrics {}.log(&self.deps, DECOM_METRIC_DECOMMISSION_BUCKET, index, &[bucket.name.clone()]);
        let pool = self.server_pools[index].clone();
        // Do not retire the bucket from the resumable queue until every
        // source version and free version is gone. In particular, an ILM
        // action queued during the walk may still be pending; marking the
        // bucket complete here would allow the source pool to be removed
        // before that action performs its logical and tier cleanup.
        let moved = match self.decommission_pool(ctx, index, &pool, bucket).await {
            Ok(()) => self.check_after_decom_bucket(ctx, index, bucket).await,
            Err(err) => Err(err),
        };
        if let Err(err) = moved {
            stop_fn(0, Some(&err));
            if context_canceled(ctx) {
                return Err(context_error(ctx).unwrap_or_else(|| anyhow::Error::from(s3lite_ctx::CtxError::Canceled)));
            }
            return Ok(Some(err));
        }
        stop_fn(0, None);
        self.retire_bucket(ctx, index, bucket).await;
        Ok(None)
    }

    // Removes the bucket from the pending buckets and persists that.
    async fn retire_bucket(&self, ctx: &Ctx, index: usize, bucket: &DecomBucketInfo) {
        let _guard = self.pool_meta_mutex.write().await;
        let done = self.pool_meta.write().bucket_done(index, bucket);
        if done {
            let metadata = self.pool_meta.read().clone();
            let saved = metadata.save(ctx, &self.server_pools).await;
            decom_log_if(ctx, saved.as_ref().err(), &[]);
        }
    }

    // removeFreeVersions removes the free versions of object from the pool
    // being decommissioned, as the scanner removes free versions: first the
    // remote object of each, then the free version. A free version is not moved.
    // In another pool it would be a delete marker on top of the object, and once
    // this pool is gone nothing would remove its remote object. A remote object
    // that is already gone is not an error.
    async fn remove_free_versions(&self, ctx: &Ctx, object: ObjectRef<'_>, free_versions: &[FileInfo]) -> Result<()> {
        for free_version in free_versions {
            self.remove_free_version(ctx, object, free_version).await?;
        }
        Ok(())
    }

    async fn remove_free_version(&self, ctx: &Ctx, object: ObjectRef<'_>, free_version: &FileInfo) -> Result<()> {
        let tuple = TierRemoteTuple {
            tier: free_version.transition_tier.clone(),
            object: free_version.transitioned_obj_name.clone(),
            version_id: free_version.transition_version_id.clone(),
        };
        let Err(error) = self.delete_tier_tuple(ctx, object.bucket, object.object, tuple).await else {
            return Ok(());
        };
        if s3lite_errkit::has(&error, &*ERR_TIER_NOT_FOUND) {
            // The free version is the only record of its remote object. It
            // stays until the tier can be reached again.
            return Err(anyhow!("unable to remove the free version {} of {}/{}: its remote object {} is in tier {}, which is not configured; \
                configure tier {} again under the same name so that the remote object and the free version can be removed: {}",
                free_version.version_id, object.bucket, object.object, free_version.transitioned_obj_name, free_version.transition_tier, free_version.transition_tier, error));
        }
        if is_err_object_not_found(&error) || is_err_version_not_found(&error) {
            return Ok(());
        }
        Err(anyhow!("unable to remove the remote object {} of a free version of {}/{} from tier {}: {}",
            free_version.transitioned_obj_name, object.bucket, object.object, free_version.transition_tier, error))
    }

    // checkAfterDecomBucket verifies that a source bucket's online drives are empty
    // before it is removed from the resumable decommission queue. ILM decisions
    // are deliberately not treated as an exemption: an expired version remains
    // until the expiry path has performed its logical delete, replication, and
    // tier cleanup.
    async fn check_after_decom_bucket(&self, ctx: &Ctx, index: usize, bucket_info: &DecomBucketInfo) -> Result<()> {
        if let Some(err) = context_error(ctx) {
            return Err(err);
        }
        for set in &self.server_pools[index].sets {
            self.check_set_empty(ctx, set, bucket_info).await?;
        }
        context_error(ctx).map_or(Ok(()), Err)
    }

    async fn check_set_empty(&self, ctx: &Ctx, set: &ErasureObjects, bucket_info: &DecomBucketInfo) -> Result<()> {
        let disks = set.get_disks();
        if disks.is_empty() {
            return Err(to_object_err(anyhow::Error::new(ErasureError::ReadQuorum), &[&bucket_info.name]));
        }
        let read_quorum = set.migration_read_quorum(disks.len());
        let mut online_count = 0;
        for disk in disks.iter().flatten() {
            if self.check_drive_empty(ctx, disk, bucket_info).await? {
                online_count += 1;
            }
        }
        if online_count < read_quorum {
            return Err(to_object_err(anyhow::Error::new(ErasureError::ReadQuorum), &[&bucket_info.name]));
        }
        Ok(())
    }

    // Checks that the drive holds no object of the bucket; false when the drive is offline.
    // Quorum listings omit minority versions, and WalkDir can skip
    // unreadable metadata. Inspect physical directory entries instead:
    // even a corrupt or truncated xl.meta must keep this pool queued.
    async fn check_drive_empty(&self, ctx: &Ctx, disk: &Arc<dyn StorageAPI>, bucket_info: &DecomBucketInfo) -> Result<bool> {
        let mut pending: Vec<String> = vec![bucket_info.prefix.clone()];
        while let Some(directory) = pending.pop() {
            if let Some(err) = context_error(ctx) {
                return Err(err);
            }
            let listed = disk.list_dir(ctx, String::new(), StoragePath::new(bucket_info.name.clone(), directory.clone()), -1).await;
            if let Some(err) = context_error(ctx) {
                return Err(err);
            }
            match listed {
                Ok(entries) => self.check_entries_empty(bucket_info, &directory, &entries, &mut pending)?,
                // A concurrent deletion can remove the directory.
                Err(err) if s3lite_errkit::has(&err, &StorageError::FileNotFound) || s3lite_errkit::has(&err, &StorageError::VolumeNotFound) => {}
                Err(err) if s3lite_errkit::has(&err, &StorageError::DiskNotFound) => return Ok(false),
                Err(err) => return Err(err),
            }
        }
        Ok(true)
    }

    // Fails on object metadata; the directories among the entries are checked next.
    fn check_entries_empty(&self, bucket_info: &DecomBucketInfo, directory: &str, entries: &[String], pending: &mut Vec<String>) -> Result<()> {
        for entry in entries {
            let name = path_join(&[directory, entry]);
            if bucket_info.name == self.sys().meta() && name.contains(DATA_USAGE_CACHE_NAME) {
                continue;
            }
            if entry == XL_STORAGE_FORMAT_FILE || entry == XL_STORAGE_FORMAT_FILE_V1 {
                return Err(anyhow!("object metadata {} remains in bucket {} after decommissioning", name, bucket_info.name));
            }
            if entry.ends_with(SLASH_SEPARATOR) {
                pending.push(name);
            }
        }
        Ok(())
    }

    async fn check_after_decom(&self, ctx: &Ctx, index: usize) -> Result<()> {
        let buckets = self.get_buckets_to_decommission(ctx).await?;
        for bucket_info in &buckets {
            self.check_after_decom_bucket(ctx, index, bucket_info).await?;
        }
        Ok(())
    }

    async fn do_decommission_in_routine(&self, ctx: &Ctx, index: usize) {
        let decommission_ctx = {
            let _guard = self.pool_meta_mutex.write().await;
            // dctx, z.decommissionCancelers[idx] = context.WithCancel(GlobalContext)
            let decommission_ctx: Ctx = Ctx::from(GLOBAL_CONTEXT.to_token());
            self.decommission_cancelers.lock()[index] = Some(decommission_ctx.clone());
            decommission_ctx
        };

        // Generate an empty request info so it can be directly modified later by audit
        let decommission_ctx = logger::set_req_info(&decommission_ctx, logger::ReqInfo::default());

        let failed = match self.decommission_in_background(&decommission_ctx, index).await {
            Ok(()) => self.verify_decommission(ctx, &decommission_ctx, index).await,
            Err(error) => {
                decom_log_if(&GLOBAL_CONTEXT, Some(&error), &[]);
                true
            }
        };
        let finished = if failed {
            // Decommission failed indicate as such.
            self.decommission_failed(&decommission_ctx, index as i32).await
        } else {
            // Complete the decommission..
            self.complete_decommission(&decommission_ctx, index as i32).await
        };
        decom_log_if(&GLOBAL_CONTEXT, finished.as_ref().err(), &[]);
    }

    // Whether the decommission of the pool failed, after all its buckets were walked.
    async fn verify_decommission(&self, ctx: &Ctx, decommission_ctx: &Ctx, index: usize) -> bool {
        let (failed, pool_cmd_line) = {
            let _guard = self.pool_meta_mutex.write().await;
            let metadata = self.pool_meta.read();
            (metadata.pools[index].decommission.as_ref().unwrap().items_decommission_failed > 0 || context_canceled(decommission_ctx), metadata.pools[index].cmd_line.clone())
        };
        if failed {
            return true;
        }
        decom_log_event(decommission_ctx, "Decommissioning complete for pool '%s', verifying for any pending objects", &[&pool_cmd_line]);
        let verified = self.check_after_decom(decommission_ctx, index).await;
        decom_log_if(ctx, verified.as_ref().err(), &[]);
        verified.is_err()
    }

    // Decommission - start decommission session.
    async fn decommission_pools(&self, ctx: &Ctx, indices: &[i32]) -> Result<()> {
        if indices.is_empty() {
            return Err(anyhow::Error::new(RequestError::InvalidArgument));
        }

        if self.single_pool() {
            return Err(anyhow::Error::new(RequestError::InvalidArgument));
        }

        // Make pool unwritable before decommissioning.
        self.start_decommission(ctx, indices).await?;

        let pools_layer = self.arc();
        let ctx = ctx.clone();
        let indices: Vec<i32> = indices.to_vec();
        spawn_supervised("decommission pools", ctx.to_token(), move || {
            pools_layer.clone().decommission_in_order(ctx.clone(), indices.clone())
        });

        // Successfully started decommissioning.
        Ok(())
    }

    // Decommission all pools serially one after the other.
    async fn decommission_in_order(self: Arc<Self>, ctx: Ctx, indices: Vec<i32>) {
        for index in indices {
            self.do_decommission_in_routine(&ctx, index as usize).await;
        }
    }
}
