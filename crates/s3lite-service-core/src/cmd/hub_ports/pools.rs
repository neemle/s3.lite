//! Narrow ports of the erasure server pools (DOS-104): what the admin API, the peer handlers and the background loops ask of the pool layer without naming it.
#![warn(unused_must_use)]
use super::super::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;

/// Decommission pools, ask their status, reload the pool metadata a peer changed.
#[async_trait::async_trait]
pub trait PoolDecommissionControl: Send + Sync {
    async fn decommission(&self, ctx: &Ctx, indices: &[i32]) -> Result<()>;
    async fn decommission_cancel(&self, ctx: &Ctx, index: i32) -> Result<()>;
    fn is_decommission_running(&self) -> bool;
    async fn status(&self, _ctx: &Ctx, index: i32) -> Result<PoolStatus>;
    async fn reload_pool_meta(&self, ctx: &Ctx) -> Result<()>;
}

/// Start, stop and persist the rebalance of the pools.
#[async_trait::async_trait]
pub trait PoolRebalanceControl: Send + Sync {
    async fn init_rebalance_meta(&self, ctx: &Ctx, buckets: &[String]) -> Result<String>;
    async fn is_rebalance_started(&self, ctx: &Ctx) -> bool;
    fn stop_rebalance(&self) -> Result<()>;
    async fn save_rebalance_stats(&self, ctx: &Ctx, pool_idx: usize, options: RebalSaveOpts) -> Result<()>;
    async fn load_rebalance_meta(&self, ctx: &Ctx) -> Result<()>;
}

/// How many pools there are and what they store.
#[async_trait::async_trait]
pub trait PoolInventory: Send + Sync {
    fn single_pool(&self) -> bool;
    /// The number of pools.
    fn pool_count(&self) -> usize;
    async fn storage_info(&self, ctx: &Ctx, metrics: bool) -> StorageInfo;
    fn clear_upload_id(&self, upload_id: &str) -> Result<()>;
}

/// Run the rebalance loop in the background (what the peer handler does when the leader asks to start it).
pub trait PoolRebalanceRunner: Send + Sync {
    fn start_rebalance(&self);
}

/// Everything the hub offers, as the one object the process state holds; consumers upcast it to the narrow trait they need.
pub trait PoolAdministrationHandle: PoolRebalanceRunner + PoolDecommissionControl + PoolRebalanceControl + PoolInventory + Send + Sync {}

impl<T: PoolRebalanceRunner + PoolDecommissionControl + PoolRebalanceControl + PoolInventory + Send + Sync> PoolAdministrationHandle for T {}

/// The pool administration of an object layer, when it is the pooled one (the typed answer to Go's `.(*erasureServerPools)`).
pub fn pool_administration(object_layer: &dyn ObjectLayer) -> Option<&dyn PoolAdministrationHandle> {
    object_layer.as_any().downcast_ref::<ErasureServerPools>().map(|pools| pools as &dyn PoolAdministrationHandle)
}
