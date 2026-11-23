use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use crate::pool_rebalance::random_rebalance::{audit_log_rebalance, spawn_rebalance_pool};

/// Methods of `ErasureServerPools` that live in this crate (an extension of the type of a lower crate).
#[allow(async_fn_in_trait)]
pub trait ErasureServerPoolsPoolRebalance4 {
    async fn rebalance_object(&self, ctx: &Ctx, pool_idx: usize, bucket: &str, reader: &mut GetObjectReader) -> Result<()>;
    fn start_rebalancing(self: &Arc<Self>);
    // The pools that take part in the rebalance, and have not completed it.
    fn participating_pools(&self) -> Vec<usize>;
    // StopRebalance signals the rebalance goroutine running on this node (if any)
    // to stop, using the context.CancelFunc(s) saved at the time ofStartRebalance.
    fn stop_rebalancing(&self) -> Result<()>;
}

impl ErasureServerPoolsPoolRebalance4 for ErasureServerPools {
    async fn rebalance_object(&self, ctx: &Ctx, pool_idx: usize, bucket: &str, reader: &mut GetObjectReader) -> Result<()> {
        let object_info = reader.obj_info.clone();
        let copy = ObjectCopy { pools: self, ctx, bucket, source_pool: pool_idx, object_info: &object_info, label: "rebalanceObject", part_checksums: false };
        let error = copy.run(reader).await;

        // defer func() { gr.Close(); auditLogRebalance(...) }()
        let _ = reader.close(); // Go ignores the returned error
        let audit = MovementAudit { api_name: "RebalanceCopyData", bucket: &object_info.bucket, object: &object_info.name, version_id: &object_info.version_id };
        audit_log_rebalance(self.deps.host, ctx, audit, error.as_ref().err()).await;
        error
    }

    fn start_rebalancing(self: &Arc<Self>) {
        let ctx;
        {
            // z.rebalMu.Lock()
            let guard = self.rebal_meta.read();
            if guard.as_ref().is_none_or(|meta| !meta.stopped_at.is_zero()) {
                // rebalance not running, nothing to do
                return;
            }
            ctx = Ctx::from(GLOBAL_CONTEXT.to_token());
            *self.rebal_cancel.lock() = Some(ctx.clone()); // to be used when rebalance-stop is called
        }

        for pool_idx in self.participating_pools() {
            // nothing to do if this node is not pool's first node (i.e pool's rebalance 'leader').
            if !self.deps.node.endpoints()[pool_idx].endpoints[0].is_local {
                continue;
            }

            spawn_rebalance_pool(self.clone(), ctx.clone(), pool_idx);
        }
    }

    // The pools that take part in the rebalance, and have not completed it.
    fn participating_pools(&self) -> Vec<usize> {
        // z.rebalMu.RLock()
        let guard = self.rebal_meta.read();
        let pool_stats = &guard.as_ref().unwrap().pool_stats;
        (0..pool_stats.len()).filter(|&pool_idx| {
            let stats = pool_stats[pool_idx].as_ref().unwrap();
            // skip pools which have completed rebalancing
            stats.info.status == REBAL_STARTED && stats.participating
        }).collect()
    }

    // StopRebalance signals the rebalance goroutine running on this node (if any)
    // to stop, using the context.CancelFunc(s) saved at the time ofStartRebalance.
    fn stop_rebalancing(&self) -> Result<()> {
        let guard = self.rebal_meta.write();
        if guard.is_none() {
            // rebalance not running in this node, nothing to do
            return Ok(());
        }

        if let Some(cancel) = self.rebal_cancel.lock().take() {
            cancel.cancel();
        }
        Ok(())
    }
}
