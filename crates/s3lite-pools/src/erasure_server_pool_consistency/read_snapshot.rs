use crate::prelude::*;
use crate::*;
use futures::future::BoxFuture;
use s3lite_ctx::Ctx;
use crate::erasure_server_pool_consistency::error_object::replica_copies_info;

// ReadSnapshot is what the pools held for one version when a data movement was checked; it answers the set layer's
// reconciliation of that version from the same reads.
pub(super) struct ReadSnapshot {
    pub(super) bucket: String,
    pub(super) object: String,
    pub(super) version_id: String,
    pub(super) copies: Vec<PoolObjInfo>,
    pub(super) err: Option<s3lite_errkit::Shared>,
}

impl ReadSnapshot {
pub(super) fn into_resolver(self, pools: Arc<ErasureServerPools>) -> GetObjectInfoFn {
        let snapshot = Arc::new(self);
        Arc::new(move |ctx: Ctx, bucket: String, object: String, options: ObjectOptions| -> BoxFuture<'static, Result<ObjectInfo>> {
            let (pools, snapshot) = (pools.clone(), snapshot.clone());
            Box::pin(async move { snapshot.resolve(&pools, &ctx, ObjectRef::new(&bucket, &object), options).await })
        })
    }

async fn resolve(&self, pools: &ErasureServerPools, ctx: &Ctx, object: ObjectRef<'_>, options: ObjectOptions) -> Result<ObjectInfo> {
        let mut options = options;
        if options.version_id.is_empty() {
            options.version_id = NULL_VERSION_ID.to_string();
        }
        if object.bucket != self.bucket || object.object != self.object || options.version_id != self.version_id {
            return pools.replica_object_info(ctx, object.bucket, object.object, options).await;
        }
        replica_copies_info(&self.copies, self.err.as_ref().map(s3lite_errkit::Shared::error), &self.bucket, &self.object, &self.version_id)
    }
}
