use crate::prelude::*;
use crate::*;
use s3lite_ports::ports::locking::RWLocker;
use s3lite_ctx::Ctx;
use crate::domain::kernel::bucketname;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use crate::erasure_server_pool::erasure_server_pools::ErasureServerPools;
use crate::erasure_server_pool::delete_marker::{invalid_upload_id, is_unknown_upload};

impl ErasureServerPools {
// Completes the upload in the first pool that knows it.
    pub(super) async fn complete_in_pools(&self, ctx: &Ctx, upload: UploadRef<'_>, uploaded_parts: Vec<CompletePart>, options: ObjectOptions) -> Result<ObjectInfo> {
        let UploadRef { bucket, object, .. } = upload;
        let mut options = options;
        if self.single_pool() {
            return self.server_pools[0].complete_multipart_upload(upload, uploaded_parts, options).await;
        }

        if options.replica_lock_reconcile || options.data_movement {
            options.replica_lock_reconcile = true;
        }
        if options.replica_object_info.is_none() && (options.replica_lock_reconcile || !options.replication_request) {
            options.replica_object_info = Some(method_value!(self.arc(), replica_object_info, (ctx, bucket, object, options), (&ctx, &bucket, &object, options)));
        }

        options.replica_content_guard = Some(self.replica_content_guard());
        for (index, pool) in self.server_pools.iter().enumerate() {
            if self.is_suspended(index) {
                continue;
            }
            let result = pool.complete_multipart_upload(upload, uploaded_parts.clone(), options.clone()).await;
            // upload id not found move to next pool
            if is_unknown_upload(&result) {
                continue;
            }
            if let Ok(completed) = &result
                && options.replica_lock_reconcile && !options.data_movement
            {
                self.retire_replica_copies(ctx, ObjectRef::new(bucket, &encode_dir_object(object)), index, completed).await?;
            }
            return result;
        }

        Err(invalid_upload_id(upload))
    }

// GetBucketInfo - returns bucket info from one of the erasure coded serverPools.
    pub async fn get_bucket_info(&self, ctx: &Ctx, bucket: &str, options: BucketOptions) -> Result<BucketInfo> {
        let mut bucket_info = match self.s3_peer.get_bucket_info(ctx, bucket, options.clone()).await {
            Ok(bucket_info) => bucket_info,
            Err(error) => return Err(to_object_err(error, &[bucket])),
        };
        // Physical existence/creation probes must not be overwritten by cached
        // metadata, which can legitimately lack Created on an unmigrated bucket.
        if options.no_metadata {
            return Ok(bucket_info);
        }

        let (metadata, meta_err) = self.deps.buckets.bucket_metadata_sys.get_value(bucket);
        if meta_err.is_ok() {
            bucket_info.created = metadata.created;
            bucket_info.versioning = metadata.versioning();
            bucket_info.object_locking = metadata.object_locking();
        }
        Ok(bucket_info)
    }

// ClearUploadID deletes given uploadID from cache
    pub fn clear_upload_id(&self, upload_id: &str) -> Result<()> {
        self.mp_cache.remove(upload_id);
        Ok(())
    }
}

impl ErasureServerPools {
// DeleteBucket - deletes a bucket on all serverPools simultaneously,
    // even if one of the serverPools fail to delete buckets, we proceed to
    // undo a successful operation.
    pub async fn delete_bucket(&self, ctx: &Ctx, bucket: &str, options: DeleteBucketOptions) -> Result<()> {
        let mut ctx = ctx.clone();
        if self.sys().is_meta_bucket(bucket) {
            return Err(BucketNameInvalid { bucket: bucket.to_string(), ..Default::default() }.into());
        }

        // Verify if bucket is valid.
        if bucketname::validate(bucket).is_err() {
            return Err(BucketNameInvalid { bucket: bucket.to_string(), ..Default::default() }.into());
        }

        let mut lock: Option<(Arc<dyn RWLocker>, LockContext)> = None;
        if !options.no_lock {
            // Lock the bucket name before creating.
            let lk = self.new_ns_lock(self.sys().tmp(), &[&format!("{bucket}.lck")]);
            let lkctx = lk.get_lock(&ctx, &self.deps.operation_timeout).await?;
            ctx = lkctx.context();
            lock = Some((lk, lkctx)); // defer lk.Unlock(lkctx)
        }

        let res = self.delete_bucket_locked(&ctx, bucket, options).await;
        if let Some((lk, lkctx)) = lock {
            lk.unlock_exclusive(lkctx);
        }
        res
    }

// body of DeleteBucket after the (deferred) bucket-name lock was taken
    pub async fn delete_bucket_locked(&self, ctx: &Ctx, bucket: &str, options: DeleteBucketOptions) -> Result<()> {
        let mut options = options;
        if !options.force {
            self.verify_bucket_empty(ctx.clone(), bucket.to_string()).await?;

            // Always pass force to the lower level
            options.force = true;
        }

        // Take the metadata writer lock before deleting anything. Failure or
        // cancellation must leave both the bucket and its metadata intact.
        let obj_api: Arc<dyn ObjectLayer> = self.arc();
        let (ctx, unlock) = match lock_bucket_metadata(self.deps.app, ctx, &obj_api, bucket).await {
            Ok(locked) => locked,
            Err(err) => return Err(to_object_err(err, &[bucket])),
        };
        // defer unlock()

        let deleted = self.s3_peer.delete_bucket(&ctx, bucket, options.clone()).await;
        // The peers answer a bucket that is not there as a bucket that is deleted (s3_peer_sys.rs), so an error here is
        // never BucketNotFound, which is the object layer's name for the volume that is not there.
        if deleted.is_ok() {
            // If site replication is configured, hold on to deleted bucket state until sites sync
            if options.sr_delete_op == MARK_DELETE {
                let _ = self.s3_peer.make_bucket(&Ctx::background(), &path_join(&[self.sys().meta(), BUCKET_META_PREFIX, DELETED_BUCKETS_PREFIX, bucket]), MakeBucketOptions::default()).await;
            }

            // Finish cleanup after a committed delete even if the client disconnects.
            // Both the bucket-name and metadata locks remain held until return.
            // TODO(port): context.WithoutCancel(ctx) keeps values but drops cancellation
            self.delete_all(&Ctx::background(), self.sys().meta(), &path_join(&[BUCKET_META_PREFIX, bucket])).await;
        }

        unlock();
        deleted.map_err(|err| to_object_err(err, &[bucket]))
    }

// Walks the bucket for one object, within a minute.
    pub(super) async fn verify_bucket_empty(&self, ctx: Ctx, bucket: String) -> Result<()> {
        let bucket = bucket.as_str();
        let (results, results_rx) = tokio::sync::mpsc::channel::<ItemOrErr<ObjectInfo>>(1);

        // context.WithTimeout(ctx, time.Minute)
        let timeout_ctx = ctx.with_timeout(Duration::from_secs(60));
        // defer cancel()
        let verify: Result<()> = async {
            if let Err(err) = self.walk(&timeout_ctx, BucketPrefix::new(bucket, ""), results, WalkOptions { limit: 1, ..Default::default() }).await {
                s3_log_if(&timeout_ctx, Some(&anyhow!("unable to verify if the bucket {bucket} is empty: {err}")), &[]);
                return Err(to_object_err(err, &[bucket]));
            }

            self.walk_verdict(&timeout_ctx, bucket, results_rx).await
        }.await;
        timeout_ctx.cancel();
        verify
    }

// The bucket is empty only when the walk ran to its end and sent nothing.
    pub(super) async fn walk_verdict(&self, ctx: &Ctx, bucket: &str, mut results_rx: tokio::sync::mpsc::Receiver<ItemOrErr<ObjectInfo>>) -> Result<()> {
        let found = tokio::select! {
            _ = ctx.cancelled() => None,
            found = results_rx.recv() => found,
        };
        // A walk that its context cut short closes the results just as a completed one does.
        if let Some(ended) = ctx.err() {
            return Err(anyhow::Error::from(ended));
        }
        found.map_or(Ok(()), |found| Err(self.bucket_not_empty_error(ctx, bucket, found)))
    }

// The error of a bucket in which the walk found an object, or failed to look.
    pub(super) fn bucket_not_empty_error(&self, ctx: &Ctx, bucket: &str, found: ItemOrErr<ObjectInfo>) -> Error {
        if let Some(err) = found.err {
            s3_log_if(ctx, Some(&anyhow!("unable to verify if the bucket {bucket} is empty: {err}")), &[]);
            return to_object_err(err, &[bucket]);
        }
        to_object_err(anyhow::Error::new(StorageError::VolumeNotEmpty), &[bucket])
    }

// deleteAll will rename bucket+prefix unconditionally across all disks to
    // sysMetaTmpDeletedBucket + unique uuid,
    // Note that set distribution is ignored so it should only be used in cases where
    // data is not distributed across sets. Errors are logged but individual
    // disk failures are not returned.
    pub async fn delete_all(&self, _ctx: &Ctx, bucket: &str, prefix: &str) {
        for servers in self.server_pools.iter() {
            for set in servers.sets.iter() {
                set.delete_all(bucket, prefix).await;
            }
        }
    }
}
