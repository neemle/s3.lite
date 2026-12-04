use super::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;

impl ErasureServerPools {
    /// The guard that options carry: refuses a replica that would replace the content of a protected version.
    pub fn replica_content_guard(&self) -> ReplicaContentGuardFn {
        let pools = self.arc();
        Arc::new(move |ctx: Ctx, bucket: String, object: String, info: ObjectInfo, open_content: ReplicaContentOpenFn| {
            let pools = pools.clone();
            Box::pin(async move { pools.guard_replica_content(&ctx, IncomingReplica { bucket, object, info, open_content }).await })
        })
    }

    pub async fn guard_replica_content(&self, ctx: &Ctx, incoming: IncomingReplica) -> Result<()> {
        let options = lookup_options(&incoming.info);
        let copies = match self.object_pool_infos(ctx, &incoming.bucket, &incoming.object, options.clone()).await {
            Ok(copies) => copies,
            // The lookup always names a version (the null one for an unversioned replica), so what it does not find is a version.
            Err(error) if is_err_version_not_found(&error) => return Ok(()),
            Err(error) => return Err(error),
        };
        for copy in copies.iter() {
            let open_stored = self.open_pool_replica(copy.index, &incoming, &options);
            verify_locked_replica(ctx, &incoming.info, &copy.obj_info, incoming.open_content.clone(), open_stored).await?;
        }
        Ok(())
    }

    fn open_pool_replica(&self, pool_index: usize, incoming: &IncomingReplica, options: &ObjectOptions) -> ReplicaContentOpenFn {
        let (pool, bucket, object, options) = (self.server_pools[pool_index].clone(), incoming.bucket.clone(), incoming.object.clone(), options.clone());
        Arc::new(move || {
            let (pool, bucket, object, options) = (pool.clone(), bucket.clone(), object.clone(), options.clone());
            Box::pin(async move { pool.get_object_n_info(ObjectRef::new(&bucket, &object), None, &::http::HeaderMap::default(), options).await })
        })
    }
}
