use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use crate::pool_rebalance::constants::{REBAL_SAVE_STATS, REBAL_SAVE_STOPPED_AT};

/// Methods of `ErasureServerPools` that live in this crate (an extension of the type of a lower crate).
#[allow(async_fn_in_trait)]
pub trait ErasureServerPoolsPoolRebalance3 {
    async fn persist_rebalance_stats(&self, ctx: &Ctx, pool_idx: usize, options: RebalSaveOpts) -> Result<()>;
    async fn save_rebalance_stats_locked(&self, ctx: &Ctx, pool_idx: usize, options: RebalSaveOpts) -> Result<()>;
}

impl ErasureServerPoolsPoolRebalance3 for ErasureServerPools {
    async fn persist_rebalance_stats(&self, ctx: &Ctx, pool_idx: usize, options: RebalSaveOpts) -> Result<()> {
        let lock = self.server_pools[0].new_ns_lock(self.sys().meta(), &[REBAL_META_NAME]);
        let lock_ctx = match lock.get_lock(ctx, &self.deps.operation_timeout).await {
            Ok(lock_ctx) => lock_ctx,
            Err(err) => {
                rebalance_log_if(ctx, Some(&anyhow!("failed to acquire write lock on {}/{}: {}", self.sys().meta(), REBAL_META_NAME, err)), &[]);
                return Err(err);
            }
        };
        let res = self.save_rebalance_stats_locked(&lock_ctx.context(), pool_idx, options).await;
        lock.unlock_exclusive(lock_ctx); // defer lock.Unlock(lkCtx)
        res
    }

    async fn save_rebalance_stats_locked(&self, ctx: &Ctx, pool_idx: usize, options: RebalSaveOpts) -> Result<()> {
        let no_lock_opts = ObjectOptions { no_lock: true, ..Default::default() };
        let mut meta = RebalanceMeta::default();
        let not_found = match meta.load_with_opts(ctx, self.server_pools[0].as_ref(), no_lock_opts.clone()).await {
            Ok(()) => false,
            Err(err) if s3lite_errkit::has(&err, &ConfigError::NotFound) => true,
            Err(err) => return Err(err),
        };

        let _guard = self.rebal_mu.write().await;

        // if not found, we store the memory metadata back
        // when rebalance status changed, will notify all nodes update status to memory, we can treat the memory metadata is the latest status
        if not_found {
            // No rebalance has run, e.g. a rebalance stop without one.
            let Some(remembered) = self.rebal_meta.read().clone() else {
                return Err(anyhow::Error::new(PoolOpError::RebalanceNotStarted));
            };
            meta = remembered;
        }

        match options {
            REBAL_SAVE_STOPPED_AT => {
                meta.stopped_at = self.deps.clock.now();
            }
            REBAL_SAVE_STATS => {
                if let Some(remembered) = self.rebal_meta.read().as_ref() {
                    meta.pool_stats[pool_idx] = remembered.pool_stats[pool_idx].clone();
                }
            }
            _ => {}
        }
        *self.rebal_meta.write() = Some(meta.clone());

        meta.save_with_opts(ctx, self.server_pools[0].as_ref(), no_lock_opts).await
    }
}
