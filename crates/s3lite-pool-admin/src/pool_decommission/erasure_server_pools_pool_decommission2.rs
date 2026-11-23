use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;

/// Methods of `ErasureServerPools` that live in this crate (an extension of the type of a lower crate).
#[allow(async_fn_in_trait)]
pub trait ErasureServerPoolsPoolDecommission2 {
    // decommissionPool moves bucket bi out of pool idx. A key below another key
    // ("k/b" under "k") is a directory inside the directory of that key, and the
    // listing does not descend into the directory of an object: a walk sees "k/b"
    // only once "k" has left the pool. The walk is repeated while it removes
    // source versions, so each pass moves the keys that the previous one
    // uncovered. Each repeat needs a version removed from the pool, which takes
    // no new writes, so the repeats end.
    async fn decommission_pool(&self, ctx: &Ctx, index: usize, pool: &Arc<ErasureSets>, bucket_info: &DecomBucketInfo) -> Result<()>;
}

impl ErasureServerPoolsPoolDecommission2 for ErasureServerPools {
    // decommissionPool moves bucket bi out of pool idx. A key below another key
    // ("k/b" under "k") is a directory inside the directory of that key, and the
    // listing does not descend into the directory of an object: a walk sees "k/b"
    // only once "k" has left the pool. The walk is repeated while it removes
    // source versions, so each pass moves the keys that the previous one
    // uncovered. Each repeat needs a version removed from the pool, which takes
    // no new writes, so the repeats end.
    async fn decommission_pool(&self, ctx: &Ctx, index: usize, pool: &Arc<ErasureSets>, bucket_info: &DecomBucketInfo) -> Result<()> {
        loop {
            if let Some(error) = context_error(ctx) {
                return Err(error);
            }
            let walked = self.decommission_pool_walk(ctx, index, pool, bucket_info).await;
            if let Some(error) = context_error(ctx) {
                return Err(error);
            }
            if walked? == 0 {
                return Ok(());
            }
        }
    }
}
