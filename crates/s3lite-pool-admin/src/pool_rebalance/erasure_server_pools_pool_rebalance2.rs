use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use crate::internal::logger;
use crate::pkg::{env, workers};
use crate::pool_rebalance::constants::ENV_REBALANCE_WORKERS;
use crate::pool_rebalance::rebalance_walk::RebalanceWalk;

/// Methods of `ErasureServerPools` that live in this crate (an extension of the type of a lower crate).
#[allow(async_fn_in_trait)]
pub trait ErasureServerPoolsPoolRebalance2 {
    // rebalanceBucket rebalances objects under bucket in poolIdx pool
    async fn rebalance_bucket(self: &Arc<Self>, ctx: &Ctx, bucket: &str, pool_idx: usize) -> Result<()>;
}

impl ErasureServerPoolsPoolRebalance2 for ErasureServerPools {
    // rebalanceBucket rebalances objects under bucket in poolIdx pool
    async fn rebalance_bucket(self: &Arc<Self>, ctx: &Ctx, bucket: &str, pool_idx: usize) -> Result<()> {
        if ctx.is_cancelled() {
            return Err(anyhow::Error::from(s3lite_ctx::CtxError::Canceled));
        }
        let ctx = logger::set_req_info(ctx, logger::ReqInfo::default());
        let policy = BucketPolicy::load(self, &ctx, bucket).await?;

        let pool = self.server_pools[pool_idx].clone();
        let mut worker_size = match env::get_int(ENV_REBALANCE_WORKERS, pool.sets.len() as i64) {
            Ok(size) => size as usize,
            Err(err) => {
                rebalance_log_if(&ctx, Some(&anyhow!("invalid workers value err: {}, defaulting to {}", err, pool.sets.len())), &[]);
                pool.sets.len()
            }
        };

        // Each decom worker needs one List() goroutine/worker
        // add that many extra workers.
        worker_size += pool.sets.len();

        let walk = Arc::new(RebalanceWalk { pools: self.clone(), ctx, pool_idx, bucket: bucket.to_string(), policy, workers: workers::sized(worker_size) });
        walk.run(&pool).await
    }
}
