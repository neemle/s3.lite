use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use crate::erasure_server_pool_delete_all::delete_all_copy::DeleteAllCopy;
use crate::erasure_server_pool_delete_all::delete_all_version::DeleteAllVersion;
use crate::erasure_server_pool_delete_all::copies_delete::{group_copies_by_version, pool_copies};

/// Methods of `ErasureServerPools` that live in this crate (an extension of the type of a lower crate).
#[allow(async_fn_in_trait)]
pub trait ErasureServerPoolsErasureServerPoolDeleteAll1 {
    // deleteAllHistory returns the versions of object in all pools, newest first,
    // with the copies of each, from the authoritative history of each pool. It
    // fails when a pool cannot tell the history.
    async fn delete_all_history(&self, ctx: &Ctx, bucket: &str, object: &str) -> Result<Vec<DeleteAllVersion>>;
}

impl ErasureServerPoolsErasureServerPoolDeleteAll1 for ErasureServerPools {
    // deleteAllHistory returns the versions of object in all pools, newest first,
    // with the copies of each, from the authoritative history of each pool. It
    // fails when a pool cannot tell the history.
    async fn delete_all_history(&self, ctx: &Ctx, bucket: &str, object: &str) -> Result<Vec<DeleteAllVersion>> {
        // TODO(port): Go uses goroutines + WaitGroup; emulated with join_all
        let results: Vec<Result<Vec<FileInfo>>> = futures::future::join_all(self.server_pools.iter().map(|pool| {
            let set = pool.get_hashed_set(object);
            async move {
                set.object_versions(ctx, bucket, object).await
            }
        })).await;
        let pool_versions = results.into_iter().collect::<Result<Vec<Vec<FileInfo>>>>()?;

        let mut copies: Vec<DeleteAllCopy> = Vec::new();
        for (pool, versions) in pool_versions.iter().enumerate() {
            copies.extend(pool_copies(pool, versions, ObjectRef::new(bucket, object))?);
        }
        // The order of lifecycleEventsAllPools and of reads.
        copies.sort_by(|left, right| right.fi.mod_time.cmp(&left.fi.mod_time));
        Ok(group_copies_by_version(copies))
    }
}
