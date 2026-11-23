use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use crate::erasure_server_pool_migration::context_migration::context_error;
use crate::erasure_server_pool_migration::moved_versions::MovedVersions;

impl ErasureServerPools {
// countAbsentMigrationVersions checks ignored walk entries without authorizing
    // their deletion. A concurrent client delete may have uncovered child keys.
    pub async fn count_absent_migration_versions(&self, ctx: &Ctx, moved: MovedVersions<'_>) -> Result<usize> {
        if let Some(error) = context_error(ctx) {
            return Err(error);
        }
        if moved.versions.is_empty() {
            return Ok(0);
        }
        let object = encode_dir_object(moved.object.object);
        let lk = self.new_ns_lock(moved.object.bucket, &object);
        let lkctx = match lk.get_lock(ctx, &self.deps.operation_timeout).await {
            Ok(lkctx) => lkctx,
            Err(error) => {
                if let Some(cerr) = context_error(ctx) {
                    return Err(cerr);
                }
                return Err(error);
            }
        };
        let res = self.server_pools[moved.source].get_hashed_set(&object).count_absent_migration_versions(&lkctx.context(), ObjectRef::new(moved.object.bucket, &object), moved.versions).await;
        lk.unlock_exclusive(lkctx);
        res
    }
}
