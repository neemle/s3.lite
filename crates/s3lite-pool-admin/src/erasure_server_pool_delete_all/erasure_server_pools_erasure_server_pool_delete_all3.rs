use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use crate::erasure_server_pool_delete_all::delete_all_version::DeleteAllVersion;
use crate::erasure_server_pool_delete_all::pool_drives::PoolDrives;

/// Methods of `ErasureServerPools` that live in this crate (an extension of the type of a lower crate).
#[allow(async_fn_in_trait)]
pub trait ErasureServerPoolsErasureServerPoolDeleteAll3 {
    // deleteAllCopies deletes every copy of the version: the older writes of
    // its ID first, the copy that reads choose last, so that a failure leaves
    // what a read returned before. It deletes on the drives that drives holds
    // for the pool of a copy.
    async fn delete_all_copies(&self, ctx: &Ctx, object: ObjectRef<'_>, version: &DeleteAllVersion, drives: &[PoolDrives]) -> Result<()>;
}

impl ErasureServerPoolsErasureServerPoolDeleteAll3 for ErasureServerPools {
    // deleteAllCopies deletes every copy of the version: the older writes of
    // its ID first, the copy that reads choose last, so that a failure leaves
    // what a read returned before. It deletes on the drives that drives holds
    // for the pool of a copy.
    async fn delete_all_copies(&self, ctx: &Ctx, object: ObjectRef<'_>, version: &DeleteAllVersion, drives: &[PoolDrives]) -> Result<()> {
        for copy in version.copies.iter().rev() {
            let set = self.server_pools[copy.pool].get_hashed_set(object.object);
            if let Err(error) = set.purge_version(ctx, object, &version.id, &drives[copy.pool]).await {
                return Err(to_object_err(error, &[object.bucket, &decode_dir_object(object.object), &version.id]));
            }
        }
        Ok(())
    }
}
