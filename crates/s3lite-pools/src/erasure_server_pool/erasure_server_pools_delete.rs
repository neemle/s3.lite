use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use crate::erasure_server_pool::erasure_server_pools::ErasureServerPools;
use crate::erasure_server_pool::delete_marker::delete_quorum_missing;
use crate::erasure_server_pool::pool_errs::PoolErrs;
use crate::erasure_server_pool::pools_delete::PoolsDelete;
use crate::erasure_server_pool::bulk_delete::BulkDelete;

impl ErasureServerPools {
// body of DeleteObject after the (deferred) lock was taken
    pub async fn delete_object_locked(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        PoolsDelete { pools: self, ctx, object: ObjectRef::new(bucket, object), options }.run().await
    }

pub async fn delete_object_from_all_pools(&self, ctx: &Ctx, object: ObjectRef<'_>, options: ObjectOptions, pool_indices: &[PoolErrs]) -> Result<ObjectInfo> {
        let mut deleted = ObjectInfo::default();

        // Delete in all server pools that reported no error or read quorum error
        // where the read quorum issue is from metadata inconsistency. The
        // poolIndices array is pre-sorted in order of latest ModTime. Retire the
        // older copies first and stop at the first failure, as
        // deleteObjectReconciled does: a failed delete then keeps the latest copy
        // in place, instead of serving an older write of the object.
        for (position, pool_err) in pool_indices.iter().enumerate().rev() {
            if let Some(err) = &pool_err.err
                && let Some(quorum) = s3lite_errkit::find::<_, InsufficientReadQuorum>(&**err)
                && quorum.type_ != RQ_INCONSISTENT_META
            {
                return Err(InsufficientWriteQuorum::default().into());
            }
            let result = self.server_pools[pool_err.index].delete_object(ctx, object.bucket, object.object, options.clone()).await;
            if position == 0 {
                // The latest copy goes last, and its result is the result.
                deleted = result?;
                break;
            }
            if let Err(err) = result
                && !is_err_object_not_found(&err) && !is_err_version_not_found(&err)
            {
                // TODO(port): Go returns dobj (Name set) together with derr
                return Err(err);
            }
        }
        deleted.name = decode_dir_object(object.object);
        Ok(deleted)
    }
}

impl ErasureServerPools {
// copyWithoutDeleteQuorum avoids starting a known unwritable cleanup. This
    // reduces partial deletion, but successful cleanup must still precede removing
    // the authoritative copy: drives can fail after this preflight.
    pub async fn copy_without_delete_quorum(&self, ctx: &Ctx, bucket: &str, object: &str, version_id: &str) -> bool {
        for pool in self.server_pools.iter().filter(|pool| delete_quorum_missing(pool, object)) {
            let read = pool.get_object_info(ctx, bucket, object, ObjectOptions { version_id: version_id.to_string(), no_lock: true, ..Default::default() }).await;
            match read {
                Ok(_) => return true,
                Err(error) if is_err_read_quorum(&error) || is_err_method_not_allowed(&error) => return true,
                Err(_) => {}
            }
        }
        false
    }
}

impl ErasureServerPools {
pub async fn delete_objects(&self, ctx: &Ctx, bucket: &str, objects: Vec<ObjectToDelete>, options: ObjectOptions) -> (Vec<DeletedObject>, Vec<Option<Error>>) {
        let deleted = vec![DeletedObject::default(); objects.len()];
        let errs: Vec<Option<Error>> = (0..objects.len()).map(|_| None).collect();
        BulkDelete { pools: self, ctx: ctx.clone(), bucket, objects, options, deleted, errs }.run().await
    }
}

impl ErasureServerPools {
// The plan of a copy that changes the object in place. Metadata must stay with the authoritative source bytes,
    // including when that pool is draining. Write allocation could select a stale duplicate and later retire the only
    // current copy.
    pub(super) async fn in_place_copy_plan(&self, ctx: &Ctx, src_bucket: &str, src_object: &str, spec: &CopySpec<'_>) -> Result<CopyObjectPlan> {
        let mut source_opts = spec.src_opts.clone();
        source_opts.no_lock = true;
        source_opts.transition = spec.dst_opts.transition.clone();
        let (_, index, error) = self.get_latest_object_info_with_idx(ctx, src_bucket, src_object, source_opts).await;
        match error {
            Some(err) => Err(err),
            None => Ok(CopyObjectPlan { pool_idx: index, ..Default::default() }),
        }
    }

// prepareCopyObject requires the same source/destination locks as CopyObject.
    // In-place changes address the exact version; new versions retain the normal
    // write placement and rewrite the data when it lives in a different pool.
    pub async fn prepare_copy_object(&self, ctx: &Ctx, spec: &CopySpec<'_>) -> Result<CopyObjectPlan> {
        let (src_bucket, dst_bucket) = (spec.src_bucket, spec.dst_bucket);
        let (src_info, src_opts, dst_opts) = (&spec.src_info, &spec.src_opts, &spec.dst_opts);
        let (src_object, dst_object) = (spec.src_object, spec.dst_object);
        check_copy_obj_args(ctx, self.sys(), dst_bucket, dst_object)?;
        let src_object = encode_dir_object(src_object);
        let dst_object = encode_dir_object(dst_object);
        let same_object = is_string_equal(&path_join(&[src_bucket, &src_object]), &path_join(&[dst_bucket, &dst_object]));
        let reference = same_object && !copy_rewrites_object_data(src_info.metadata_only && !src_info.legacy, src_opts, dst_opts);
        let in_place = reference && (!dst_opts.version_id.is_empty() && src_opts.version_id == dst_opts.version_id || !dst_opts.versioned && src_opts.version_id.is_empty());
        if in_place {
            return self.in_place_copy_plan(ctx, src_bucket, &src_object, spec).await;
        }
        let index = self.get_pool_idx_no_lock(ctx, dst_bucket, &dst_object, src_info.size).await?;
        let mut plan = CopyObjectPlan { pool_idx: index, ..Default::default() };
        if reference && !self.single_pool() {
            let mut source_opts = src_opts.clone();
            source_opts.no_lock = true;
            let (_, source_pool, error) = self.get_latest_object_info_with_idx(ctx, src_bucket, &src_object, source_opts).await;
            if let Some(error) = error {
                return Err(error);
            }
            plan.rewrite = source_pool != index;
        }
        Ok(plan)
    }
}
