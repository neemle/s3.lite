use crate::prelude::*;
use crate::*;
use s3lite_ports::ports::locking::RWLocker;
use s3lite_ctx::Ctx;
use crate::erasure_server_pool::erasure_server_pools::ErasureServerPools;
use crate::erasure_server_pool::delete_marker::{invalid_upload_id, is_unknown_upload};

impl ErasureServerPools {
// Copies a part of an object from source hashedSet to destination hashedSet.
    pub async fn copy_object_part(&self, ctx: &Ctx, spec: CopyPartSpec<'_>) -> Result<PartInfo> {
        let CopyPartSpec { copy, upload_id, part_id, .. } = spec;
        let CopySpec { src_bucket, src_object, dst_bucket, dst_object, mut src_info, dst_opts, .. } = copy;
        check_new_multipart_args(ctx, self.sys(), src_bucket, src_object)?;

        // PutObjReader is shared (Arc) in ObjectInfo; PutObjectPart needs exclusive access.
        let pr_arc = src_info.put_obj_reader.as_mut().unwrap();
        if Arc::get_mut(pr_arc).is_none() {
            // TODO(compile): shared reader; sealMD5Fn (a non-Clone Box) cannot be carried over to the private copy
            *pr_arc = Arc::new(PutObjReader { reader: pr_arc.reader.clone(), raw_reader: pr_arc.raw_reader.clone(), checksum_reader: pr_arc.checksum_reader.clone(), seal_md5_fn: None });
        }
        let pr_data = Arc::get_mut(pr_arc).unwrap();
        self.put_object_part(ctx, PartRef { upload: UploadRef::new(dst_bucket, dst_object, upload_id), part_id }, pr_data, dst_opts).await
    }

// PutObjectPart - writes part of an object to hashedSet based on the object name.
    pub async fn put_object_part(&self, ctx: &Ctx, part: PartRef<'_>, data: &mut PutObjReader, options: ObjectOptions) -> Result<PartInfo> {
        let UploadRef { bucket, object, upload_id } = part.upload;
        check_put_object_part_args(ctx, self.sys(), bucket, object, upload_id)?;

        if self.single_pool() {
            let _ = self.get_pool_idx(ctx, bucket, object, data.size()).await?;
            return self.server_pools[0].put_object_part(part, data, options).await;
        }

        for (index, pool) in self.server_pools.iter().enumerate() {
            if self.is_suspended(index) {
                continue;
            }
            let result = pool.put_object_part(part, data, options.clone()).await;
            // Look for information on the next pool; any other unhandled errors such as quorum return.
            if !is_unknown_upload(&result) {
                return result;
            }
        }

        Err(invalid_upload_id(part.upload))
    }

pub async fn get_multipart_info(&self, ctx: &Ctx, upload: UploadRef<'_>, options: ObjectOptions) -> Result<MultipartInfo> {
        check_list_parts_args(ctx, self.sys(), upload.bucket, upload.object, upload.upload_id)?;

        let upload_id_lock = self.upload_idns_lock(upload.bucket, upload.object, upload.upload_id);
        let lkctx = upload_id_lock.get_r_lock(ctx, &self.deps.operation_timeout).await?;
        let ctx = lkctx.context();
        let res = self.get_multipart_info_locked(&ctx, upload, options).await;
        upload_id_lock.r_unlock(lkctx); // defer uploadIDLock.RUnlock(lkctx)
        res
    }

pub async fn get_multipart_info_locked(&self, _ctx: &Ctx, upload: UploadRef<'_>, options: ObjectOptions) -> Result<MultipartInfo> {
        if self.single_pool() {
            return self.server_pools[0].get_multipart_info(upload, options).await;
        }

        for (index, pool) in self.server_pools.iter().enumerate() {
            if self.is_suspended(index) {
                continue;
            }
            let result = pool.get_multipart_info(upload, options.clone()).await;
            // upload id not found, continue to the next pool; any other unhandled error return right here.
            if !is_unknown_upload(&result) {
                return result;
            }
        }

        Err(invalid_upload_id(upload))
    }

// ListObjectParts - lists all uploaded parts to an object in hashedSet.
    pub async fn list_object_parts(&self, ctx: &Ctx, upload: UploadRef<'_>, page: PartsPage, options: ObjectOptions) -> Result<ListPartsInfo> {
        check_list_parts_args(ctx, self.sys(), upload.bucket, upload.object, upload.upload_id)?;

        let upload_id_lock = self.upload_idns_lock(upload.bucket, upload.object, upload.upload_id);
        let lkctx = upload_id_lock.get_r_lock(ctx, &self.deps.operation_timeout).await?;
        let ctx = lkctx.context();
        let res = self.list_object_parts_locked(&ctx, upload, page, options).await;
        upload_id_lock.r_unlock(lkctx); // defer uploadIDLock.RUnlock(lkctx)
        res
    }

pub async fn list_object_parts_locked(&self, _ctx: &Ctx, upload: UploadRef<'_>, page: PartsPage, options: ObjectOptions) -> Result<ListPartsInfo> {
        if self.single_pool() {
            return self.server_pools[0].list_object_parts(upload, page, options).await;
        }

        for (index, pool) in self.server_pools.iter().enumerate() {
            if self.is_suspended(index) {
                continue;
            }
            let result = pool.list_object_parts(upload, page, options.clone()).await;
            if !is_unknown_upload(&result) {
                return result;
            }
        }

        Err(invalid_upload_id(upload))
    }

// Aborts an in-progress multipart operation on hashedSet based on the object name.
    pub async fn abort_multipart_upload(&self, ctx: &Ctx, upload: UploadRef<'_>, options: ObjectOptions) -> Result<()> {
        check_abort_multipart_args(ctx, self.sys(), upload.bucket, upload.object, upload.upload_id)?;
        if let Err(error) = self.get_bucket_info(ctx, upload.bucket, BucketOptions::default()).await {
            return Err(to_object_err(error, &[upload.bucket]));
        }

        // Unlock cancels the derived lock context before this notification runs.
        // Keep the request context so successful cancellation reaches peer caches.
        let res = self.abort_multipart_upload_locked(ctx, upload, options).await;
        if res.is_ok() {
            self.mp_cache.remove(upload.upload_id);
            self.deps.notify.notification_sys.delete_upload_id(ctx, upload.upload_id).await;
        }
        res
    }

pub async fn abort_multipart_upload_locked(&self, ctx: &Ctx, upload: UploadRef<'_>, options: ObjectOptions) -> Result<()> {
        let lk = self.upload_idns_lock(upload.bucket, upload.object, upload.upload_id);
        let lkctx = lk.get_lock(ctx, &self.deps.operation_timeout).await?;
        let res = self.abort_in_first_pool(upload, options).await;
        lk.unlock_exclusive(lkctx); // defer lk.Unlock(lkctx)
        res
    }

pub(super) async fn abort_in_first_pool(&self, upload: UploadRef<'_>, options: ObjectOptions) -> Result<()> {
        for (index, pool) in self.server_pools.iter().enumerate() {
            if self.is_suspended(index) {
                continue;
            }
            // Preserve the default first-matching-pool behavior.
            if pool.get_hashed_set(upload.object).perform_abort_multipart_upload(upload.bucket, upload.object, upload.upload_id, options.clone()).await? {
                return Ok(());
            }
        }
        Err(invalid_upload_id(upload))
    }

// CompleteMultipartUpload - completes a pending multipart transaction, on hashedSet based on object name.
    pub async fn complete_multipart_upload(&self, ctx: &Ctx, upload: UploadRef<'_>, uploaded_parts: Vec<CompletePart>, options: ObjectOptions) -> Result<ObjectInfo> {
        check_complete_multipart_args(ctx, self.sys(), upload.bucket, upload.object, upload.upload_id)?;

        let res = self.complete_multipart_upload_inner(ctx, upload, uploaded_parts, options).await;
        // defer func() { if err == nil { z.mpCache.Delete(uploadID); globalNotificationSys.DeleteUploadID(ctx, uploadID) } }()
        if res.is_ok() {
            self.mp_cache.remove(upload.upload_id);
            self.deps.notify.notification_sys.delete_upload_id(ctx, upload.upload_id).await;
        }
        res
    }

pub async fn complete_multipart_upload_inner(&self, ctx: &Ctx, upload: UploadRef<'_>, uploaded_parts: Vec<CompletePart>, options: ObjectOptions) -> Result<ObjectInfo> {
        let mut options = options;
        // Take the object lock before the upload lock for every pool count.
        // UploadPartCopy holds its source read lock while it reads upload
        // metadata, including when the source and destination are the same key.
        let mut lock: Option<(Arc<dyn RWLocker>, LockContext)> = None;
        let mut ctx = ctx.clone();
        if !options.no_lock {
            let lk = self.new_object_ns_lock(upload.bucket, &encode_dir_object(upload.object));
            let lkctx = lk.get_lock(&ctx, &self.deps.operation_timeout).await?;
            ctx = lkctx.context();
            lock = Some((lk, lkctx)); // defer lk.Unlock(lkctx)
        }
        options.no_lock = true;

        let res = self.complete_multipart_upload_locked(&ctx, upload, uploaded_parts, options).await;
        if let Some((lk, lkctx)) = lock {
            lk.unlock_exclusive(lkctx);
        }
        res
    }

pub async fn complete_multipart_upload_locked(&self, ctx: &Ctx, upload: UploadRef<'_>, uploaded_parts: Vec<CompletePart>, options: ObjectOptions) -> Result<ObjectInfo> {
        let mut options = options;
        if !self.single_pool() {
            self.check_completion_conditions(ctx, upload, &mut options).await?;
        }

        // Hold write locks to verify uploaded parts, also disallows any
        // parallel PutObjectPart() requests.
        // An empty upload ID would name the object lock itself, which this
        // completion holds or takes later: let the storage layer return its
        // normal missing bucket/upload error instead.
        if upload.upload_id.is_empty() {
            return self.complete_in_pools(ctx, upload, uploaded_parts, options).await;
        }
        let upload_id_lock = self.upload_idns_lock(upload.bucket, upload.object, upload.upload_id);
        let wlkctx = upload_id_lock.get_lock(ctx, &self.deps.operation_timeout).await?;
        let res = self.complete_in_pools(&wlkctx.context(), upload, uploaded_parts, options).await;
        upload_id_lock.unlock_exclusive(wlkctx); // defer uploadIDLock.Unlock(wlkctx)
        res
    }

// A conditional completion must be evaluated against the logical
    // latest object across pools, under the object write lock held for
    // this operation. The pool hosting the upload may only hold a stale
    // duplicate, so its set-local check would both accept an outdated
    // ETag and reject the current one. An unreadable pool is not
    // absence: it may hold the newest copy, so a read that cannot be
    // verified fails the request instead of passing the condition.
    // Once satisfied, the callback is cleared so the set layer does not
    // re-evaluate it against its local copy.
    pub(super) async fn check_completion_conditions(&self, ctx: &Ctx, upload: UploadRef<'_>, options: &mut ObjectOptions) -> Result<()> {
        let encoded = encode_dir_object(upload.object);
        if options.check_precond_fn.is_some() {
            self.check_current_preconditions(ctx, upload.bucket, &encoded, options).await?;
            options.check_precond_fn = None;
        }
        if options.data_movement {
            let resolve = self.check_data_movement_copies(ctx, upload.bucket, &encoded, options.clone()).await?;
            options.replica_object_info = Some(resolve);
        }
        Ok(())
    }
}
