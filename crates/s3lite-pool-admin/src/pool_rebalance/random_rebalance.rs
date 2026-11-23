use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use s3lite_rt::supervisor::spawn_supervised;
use crate::pool_rebalance::constants::REBALANCE_METRIC_REBALANCE_BUCKETS;

pub(super) fn random_save_interval() -> Duration {
    Duration::from_secs(5) + Duration::from_secs_f64(5.0 * rand::random::<f64>())
}

// Reports a call of a rebalance to the audit log.
pub async fn audit_log_rebalance(runtime: HostPorts<'_>, ctx: &Ctx, audit: MovementAudit<'_>, err: Option<&Error>) {
    audit_log_movement(runtime, ctx, "rebalance", audit, err);
}

/// Rebalances one pool, supervised: a panic restarts it (the rebalance state is read again from the saved meta).
pub(super) fn spawn_rebalance_pool(z: Arc<ErasureServerPools>, ctx: Ctx, pool_idx: usize) {
    spawn_supervised("rebalance pool", ctx.to_token(), move || {
        let (z, ctx) = (z.clone(), ctx.clone());
        async move {
            let stopfn = RebalanceMetrics {}.log(&z.deps, REBALANCE_METRIC_REBALANCE_BUCKETS, pool_idx, &[]);
            let error = z.rebalance_buckets(&ctx, pool_idx).await;
            stopfn(0, error.as_ref().err());
        }
    });
}
