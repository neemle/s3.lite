use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use crate::erasure_server_pool_delete_all::delete_all_purge::DeleteAllPurge;

/// Methods of `ErasureServerPools` that live in this crate (an extension of the type of a lower crate).
#[allow(async_fn_in_trait)]
pub trait ErasureServerPoolsErasureServerPoolDeleteAll2 {
    // deleteAllVersions deletes every version of object, whose expiry of all
    // versions opts describe, and nothing else, see the comment above. The
    // caller holds the object lock. It returns the approved latest version, and
    // what it confirmed in opts.DeleteAllResult, also on an error. A key without
    // versions is a success that removes nothing.
    async fn delete_all_versions(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo>;
}

impl ErasureServerPoolsErasureServerPoolDeleteAll2 for ErasureServerPools {
    // deleteAllVersions deletes every version of object, whose expiry of all
    // versions opts describe, and nothing else, see the comment above. The
    // caller holds the object lock. It returns the approved latest version, and
    // what it confirmed in opts.DeleteAllResult, also on an error. A key without
    // versions is a success that removes nothing.
    async fn delete_all_versions(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        // TODO(port): Go returns (ObjectInfo{Bucket, Name}, err) on failure; only the error is returned here
        let result = options
            .delete_all_result
            .clone()
            .unwrap_or_else(|| Arc::new(parking_lot::Mutex::new(DeleteAllResult::default())));
        *result.lock() = DeleteAllResult::default();
        DeleteAllPurge { pools: self, ctx, object: ObjectRef::new(bucket, object), name: decode_dir_object(object), options: &options, result }.run().await
    }
}
