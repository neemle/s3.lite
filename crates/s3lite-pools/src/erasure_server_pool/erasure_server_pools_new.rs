use crate::prelude::*;
use crate::*;
use s3lite_ports::ports::locking::RWLocker;
use s3lite_ctx::Ctx;
use crate::erasure_server_pool::erasure_server_pools::ErasureServerPools;
use crate::erasure_server_pool::delete_marker::max_keys_plus_one;
use crate::erasure_server_pool::object_listing::ObjectListing;

impl ErasureServerPools {
pub async fn list_objects_generic(&self, ctx: &Ctx, args: ListObjectsArgs<'_>, v1: bool) -> Result<ListObjectsInfo> {
        let mut options = ListPathOptions {
            v1,
            bucket: args.bucket.to_string(),
            prefix: args.prefix.to_string(),
            separator: args.delimiter.to_string(),
            limit: max_keys_plus_one(args.max_keys, !args.marker.is_empty()),
            marker: args.marker.to_string(),
            incl_deleted: false,
            ask_disks: self.deps.api_config.get_list_quorum(),
            host: Some(self.deps.metacache.host()),
            ..Default::default()
        };
        options.set_bucket_meta(ctx).await;
        ObjectListing { pools: self, ctx, args, options }.run().await
    }

// ListMultipartUploads lists the open uploads of the bucket from the drives (not from the cache of the uploads this
    // process started, which a restart empties), then applies the S3 prefix, delimiter, marker and page rules once.
    pub async fn list_multipart_uploads(&self, ctx: &Ctx, args: ListUploadsArgs<'_>) -> Result<ListMultipartsInfo> {
        let ListUploadsArgs { bucket, prefix, key_marker, upload_id_marker, delimiter, max_uploads } = args;
        check_list_multipart_args(self.sys(), bucket, prefix, key_marker, upload_id_marker)?;
        if let Err(error) = self.get_bucket_info(ctx, bucket, BucketOptions::default()).await {
            return Err(to_object_err(error, &[bucket]));
        }
        let mut uploads = self.list_stored_multipart_uploads(ctx, bucket).await?;
        if !prefix.is_empty() {
            uploads.extend(self.list_key_multipart_uploads(bucket, prefix).await?);
        }
        Ok(UploadsPagination { prefix, key_marker, upload_id_marker, delimiter, max_uploads }.paginate(uploads))
    }

// Initiate a new multipart upload on a hashedSet based on object name.
    pub async fn new_multipart_upload(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<NewMultipartUploadResult> {
        check_new_multipart_args(ctx, self.sys(), bucket, object)?;

        let res = self.new_multipart_upload_inner(ctx, bucket, object, options).await;
        // defer func() { if err == nil && mp != nil { z.mpCache.Store(...) } }()
        if let Ok(mp) = &res {
            self.mp_cache.insert(mp.upload_id.clone(), MultipartInfo {
                bucket: bucket.to_string(),
                object: object.to_string(),
                upload_id: mp.upload_id.clone(),
                initiated: self.deps.clock.now(),
                ..Default::default()
            });
        }
        res
    }

pub async fn new_multipart_upload_inner(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<NewMultipartUploadResult> {
        let mut options = options;
        if self.single_pool() {
            return self.server_pools[0].new_multipart_upload(ctx, bucket, object, options).await;
        }

        // The upload goes to the pool of a pending upload of the key or to the
        // pool selected by capacity; neither has to hold the current object. As
        // for PutObject, public write conditions compare the logical current
        // object under the pools-layer write lock, which is kept while the upload
        // is placed. Replica and data-movement callbacks keep their set-layer
        // semantics.
        if options.check_precond_fn.is_none() || options.replication_request || options.replica_lock_reconcile || options.data_movement {
            return self.new_multipart_upload_tail(ctx, ObjectRef::new(bucket, object), options, false).await;
        }
        let encoded = encode_dir_object(object);
        let mut ctx = ctx.clone();
        let mut lock: Option<(Arc<dyn RWLocker>, LockContext)> = None;
        if !options.no_lock {
            let lk = self.new_ns_lock(bucket, &[&encoded]);
            let lkctx = lk.get_lock(&ctx, &self.deps.operation_timeout).await?;
            ctx = lkctx.context();
            lock = Some((lk, lkctx)); // defer lk.Unlock(lkctx)
            options.no_lock = true;
        }
        let res = self.place_conditional_upload(&ctx, ObjectRef::new(bucket, object), &encoded, options).await;
        if let Some((lk, lkctx)) = lock {
            lk.unlock_exclusive(lkctx);
        }
        res
    }

// Starts the upload once its public write condition holds.
    pub(super) async fn place_conditional_upload(&self, ctx: &Ctx, object: ObjectRef<'_>, encoded: &str, options: ObjectOptions) -> Result<NewMultipartUploadResult> {
        let mut options = options;
        self.check_current_preconditions(ctx, object.bucket, encoded, &options).await?;
        // Do not repeat an accepted condition against the destination's copy.
        options.check_precond_fn = None;
        self.new_multipart_upload_tail(ctx, object, options, true).await
    }

pub async fn new_multipart_upload_tail(&self, ctx: &Ctx, object: ObjectRef<'_>, options: ObjectOptions, locked: bool) -> Result<NewMultipartUploadResult> {
        let ObjectRef { bucket, object } = object;
        for (index, pool) in self.server_pools.iter().enumerate() {
            if self.is_suspended(index) || self.is_pool_rebalancing(index) {
                continue;
            }

            let result = pool.list_multipart_uploads_exact(ctx, bucket, object).await?;
            // If there is a multipart upload with the same bucket/object name,
            // create the new multipart in the same pool, this will avoid
            // creating two multiparts uploads in two different pools
            if !result.uploads.is_empty() {
                return self.server_pools[index].new_multipart_upload(ctx, bucket, object, options).await;
            }
        }

        // any parallel writes on the object will block for this poolIdx
        // to return since this holds a read lock on the namespace, or the
        // write lock taken above for a conditional upload.
        let index = self.get_write_pool_idx(ctx, ObjectRef::new(bucket, object), -1, locked).await?;

        if options.data_movement && index == options.src_pool_idx {
            return Err(DataMovementOverwriteErr {
                bucket: bucket.to_string(),
                object: object.to_string(),
                version_id: options.version_id.clone(),
                err: Some(anyhow::Error::new(RebalanceError::SrcDstPoolSame).into()),
            }.into());
        }

        self.server_pools[index as usize].new_multipart_upload(ctx, bucket, object, options).await
    }
}
