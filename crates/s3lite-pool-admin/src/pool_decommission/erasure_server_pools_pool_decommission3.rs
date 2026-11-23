use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use crate::internal::logger;
use crate::pool_decommission::pool_walk::PoolWalk;

/// Methods of `ErasureServerPools` that live in this crate (an extension of the type of a lower crate).
#[allow(async_fn_in_trait)]
pub trait ErasureServerPoolsPoolDecommission3 {
    // decommissionPoolWalk walks bucket bi of pool idx once and returns the number
    // of snapshot versions verified absent from every online source drive afterwards.
    async fn decommission_pool_walk(&self, ctx: &Ctx, index: usize, pool: &Arc<ErasureSets>, bucket_info: &DecomBucketInfo) -> Result<i64>;
}

impl ErasureServerPoolsPoolDecommission3 for ErasureServerPools {
    // decommissionPoolWalk walks bucket bi of pool idx once and returns the number
    // of snapshot versions verified absent from every online source drive afterwards.
    async fn decommission_pool_walk(&self, ctx: &Ctx, index: usize, pool: &Arc<ErasureSets>, bucket_info: &DecomBucketInfo) -> Result<i64> {
        if let Some(err) = context_error(ctx) {
            return Err(err);
        }
        let ctx = logger::set_req_info(ctx, logger::ReqInfo::default());
        let walk = Arc::new(PoolWalk::new(self.arc(), ctx, index, pool, bucket_info).await?);
        walk.run(pool).await
    }
}
