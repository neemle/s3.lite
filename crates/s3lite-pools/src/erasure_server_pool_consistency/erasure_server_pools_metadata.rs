use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use crate::erasure_server_pool_consistency::error_object::shares_tier_object;
use crate::erasure_server_pool_consistency::metadata_change::MetadataChange;
use crate::erasure_server_pool_consistency::reconciled_delete::ReconciledDelete;
use crate::erasure_server_pool_consistency::delete_batch::DeleteBatch;
use crate::erasure_server_pool_consistency::reconciled_batch_delete::ReconciledBatchDelete;

impl ErasureServerPools {
// metadataPoolInfos resolves an unqualified metadata request to one logical
    // version before collecting its copies, rather than mixing different versions.
    pub async fn metadata_pool_infos(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<Vec<PoolObjInfo>> {
        let mut options = options;
        let copies = self.object_pool_infos(ctx, bucket, object, options.clone()).await?;
        if copies[0].obj_info.delete_marker {
            return Err(Error::new(MethodNotAllowed { bucket: bucket.to_string(), object: decode_dir_object(object), version_id: options.version_id.clone(), ..Default::default() }));
        }
        if options.version_id.is_empty() {
            options.version_id = migration_version_key(&copies[0].obj_info.version_id);
            return self.object_pool_infos(ctx, bucket, object, options).await;
        }
        Ok(copies)
    }

pub async fn update_pool_metadata(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        let mut options = options;
        let copies = self.metadata_pool_infos(ctx, bucket, object, options.clone()).await?;
        let change = MetadataChange::evaluate(&copies, &options).await?;
        options.version_id = change.version_id.clone();
        options.no_lock = true;
        options.set_eval_metadata_fn(eval_metadata_fn_sync(move |object_info: &mut ObjectInfo, _err: Option<Error>| -> (ReplicateDecision, Option<Error>) {
            change.apply(object_info);
            (ReplicateDecision::default(), None)
        }));
        let mut primary = ObjectInfo::default();
        for copy in &copies {
            let updated = self.server_pools[copy.index].put_object_metadata(ctx, bucket, object, options.clone()).await?;
            if copy.index == copies[0].index {
                primary = updated;
            }
        }
        Ok(primary)
    }
}

impl ErasureServerPools {
// retireReplicaCopies runs only after committing a replacement. Failures are
    // returned to the caller, so a stale copy cannot be hidden behind a successful
    // response. Data movement owns its source cleanup and does not use this helper.
    pub async fn retire_replica_copies(&self, ctx: &Ctx, object: ObjectRef<'_>, keep: usize, object_info: &ObjectInfo) -> Result<()> {
        let version_id = migration_version_key(&object_info.version_id);
        let copies = self.object_pool_infos(ctx, object.bucket, object.object, ObjectOptions { version_id: version_id.clone(), ..Default::default() }).await?;
        let Some(retained) = copies.iter().find(|copy| copy.index == keep) else {
            return Err(Error::new(VersionNotFound { bucket: object.bucket.to_string(), object: decode_dir_object(object.object), version_id, ..Default::default() }));
        };
        for (position, copy) in copies.iter().enumerate() {
            if copy.index == keep {
                continue;
            }
            let options = ObjectOptions {
                version_id: version_id.clone(),
                no_lock: true,
                no_audit_log: true,
                skip_free_version: shares_tier_object(&copy.obj_info, std::slice::from_ref(retained)) || shares_tier_object(&copy.obj_info, &copies[position + 1..]),
                ..Default::default()
            };
            let result = self.server_pools[copy.index].delete_object(ctx, object.bucket, object.object, options).await;
            if let Err(err) = result
                && !is_err_object_not_found(&err) && !is_err_version_not_found(&err)
            {
                return Err(err);
            }
        }
        Ok(())
    }

// deleteObjectReconciled evaluates any condition once against the logical
    // version, then removes all its copies under the same lock as pooled writers.
    pub async fn delete_object_reconciled(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        let copies = match self.object_pool_infos(ctx, bucket, object, options.clone()).await {
            Ok(copies) => copies,
            Err(err) => {
                // A purge names its version, so what the lookup does not find is that version.
                if options.is_version_purge() && is_err_version_not_found(&err) {
                    self.check_purge_absent(ctx, bucket, object, &options.version_id).await?;
                }
                return Err(err);
            }
        };
        ReconciledDelete { pools: self, ctx, object: ObjectRef::new(bucket, object), options, copies }.run().await
    }

// deleteObjectsReconciled removes data while retaining each item's authoritative
    // copy until every other pool has completed its cleanup. The caller holds the
    // pools-layer write locks and separates marker creation from this batch.
    pub async fn delete_objects_reconciled(&self, ctx: &Ctx, batch: DeleteBatch<'_>, options: ObjectOptions) -> (Vec<DeletedObject>, Vec<Option<Error>>) {
        ReconciledBatchDelete::new(self, ctx, batch, options).run().await
    }
}
