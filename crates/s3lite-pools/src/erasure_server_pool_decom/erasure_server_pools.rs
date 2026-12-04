use crate::prelude::*;
use crate::*;
use s3lite_rt::supervisor::spawn_supervised;
use s3lite_ctx::Ctx;
use crate::erasure_server_pool_decom::pool_meta::PoolMeta;
use crate::erasure_server_pool_decom::pool_order::new_pool_meta;
use crate::erasure_server_pool_decom::constants::DECOMMISSION_RESUME_SETTLE;
use crate::erasure_server_pool_decom::pool_meta_corrupt::PoolMetaCorrupt;

#[cfg(test)]
#[path = "erasure_server_pools_tests.rs"]
mod erasure_server_pools_tests;

impl ErasureServerPools {
// Init() initializes pools and saves additional information about them
    // in 'pool.bin', this is eventually used for decommissioning the pool.
    pub async fn initialize(&self, ctx: &Ctx) -> Result<()> {
        self.initialize_resuming_after(ctx, DECOMMISSION_RESUME_SETTLE).await
    }

// Initializes the pools; a decommission that was running resumes after `settle`.
    pub async fn initialize_resuming_after(&self, ctx: &Ctx, settle: Duration) -> Result<()> {
        // Load the rebalance record of the drives if they hold one. The load answers for every drive: a record
        // it cannot read is logged there and the node goes on without one, so the rebalance routine starts here
        // in every case.
        self.load_rebalance_meta(ctx).await.ok();
        self.arc().start_rebalance();

        let (metadata, degraded) = self.load_pool_meta(ctx).await?;
        self.adopt_pool_meta(ctx, &metadata, degraded).await?;

        let pools = metadata.return_resumable_pools();
        let mut pool_indices: Vec<i32> = Vec::with_capacity(pools.len());
        for pool in &pools {
            let index = self.deps.node.endpoints().get_pool_idx(&pool.cmd_line);
            if index == -1 {
                return Err(anyhow!("unexpected state present for decommission status pool({}) not found", pool.cmd_line));
            }
            pool_indices.push(index as i32);
        }

        if !pool_indices.is_empty() && self.deps.node.endpoints().0[pool_indices[0] as usize].endpoints[0].is_local {
            self.spawn_decommission_resume(ctx, pool_indices, pools, settle);
        }

        Ok(())
    }

// The pool metadata of the drives, and whether it had to be given up.
    async fn load_pool_meta(&self, ctx: &Ctx) -> Result<(PoolMeta, bool)> {
        let mut metadata = PoolMeta::default();
        // A pool.bin that is there but unusable (damaged, written by a newer version) must not keep the server
        // from starting: continue as if there were no decommission state, log it, and leave the file as it is
        // (nothing is saved over it until an admin action writes pool state again), so it can be inspected.
        if let Err(error) = metadata.load(ctx, self.server_pools[0].as_ref(), &self.server_pools).await {
            if s3lite_errkit::find::<_, PoolMetaCorrupt>(&error).is_none() {
                return Err(error);
            }
            decom_log_if(ctx, Some(&anyhow!("pool.bin is not usable, continuing without decommission state (the file is left untouched): {error}")), &[]);
            return Ok((PoolMeta::default(), true));
        }
        Ok((metadata, false))
    }

// Makes the loaded pool metadata the one of this layer; a changed set of pools writes it fresh.
    async fn adopt_pool_meta(&self, ctx: &Ctx, metadata: &PoolMeta, degraded: bool) -> Result<()> {
        // if no update is needed return right away.
        if !metadata.validate(&self.server_pools) {
            let _guard = self.pool_meta_mutex.write().await;
            *self.pool_meta.write() = metadata.clone();
            return Ok(());
        }
        let new_meta = new_pool_meta(self, metadata);
        if !degraded {
            new_meta.save(ctx, &self.server_pools).await?;
        }
        let _guard = self.pool_meta_mutex.write().await;
        *self.pool_meta.write() = new_meta;
        Ok(())
    }

fn spawn_decommission_resume(&self, ctx: &Ctx, pool_indices: Vec<i32>, pools: Vec<PoolStatus>, settle: Duration) {
        let (pools_layer, ctx) = (self.arc(), ctx.clone());
        spawn_supervised("decommission resume", ctx.to_token(), move || {
            let (pools_layer, ctx, pool_indices, pools) = (pools_layer.clone(), ctx.clone(), pool_indices.clone(), pools.clone());
            async move { pools_layer.resume_decommission(ctx, pool_indices, pools, settle).await }
        });
    }

// Restarts the decommission routine of each pool, one after the other.
    async fn restart_in_routines(&self, ctx: &Ctx, pool_indices: &[i32]) {
        for index in pool_indices {
            self.engine().restart_decommission(ctx, *index as usize).await;
        }
    }

// Resumes the decommission of the pools after `settle`, the time the cluster gets to stabilize.
    pub async fn resume_decommission(self: Arc<Self>, ctx: Ctx, pool_indices: Vec<i32>, pools: Vec<PoolStatus>, settle: Duration) {
        if sleep_context(&ctx, settle).await.is_err() {
            return;
        }
        loop {
            let Err(error) = self.decommission(&ctx, &pool_indices).await else {
                return;
            };
            if s3lite_errkit::has(&error, &PoolOpError::DecommissionAlreadyRunning) {
                // A previous decommission running found restart it.
                self.restart_in_routines(&ctx, &pool_indices).await;
                return;
            }
            if !config_retriable_errors(Some(&error)) {
                decom_log_if(&ctx, Some(&anyhow!("Unable to resume decommission of pool {pools:?}: {error}")), &[]);
                return;
            }
            decom_log_if(&ctx, Some(&anyhow!("Unable to resume decommission of pools {pools:?}: {error}: retrying..")), &[]);
            let jitter = self.deps.rng.next_f64();
            tokio::time::sleep(Duration::from_secs(1) + Duration::from_secs_f64(jitter * 5.0)).await;
        }
    }
}
