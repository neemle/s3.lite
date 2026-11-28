use crate::{
    BatchRotatePools, PoolDecommissionControl, PoolInventory, PoolRebalanceControl, PoolRebalanceRunner, PoolStatus,
    PoolsMaintenance, RebalSaveOpts, TierRemoteOwnership, TierRemoteTuple,
};
use anyhow::Result;
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_types::{
    cmd::{ObjectInfo, StorageInfo},
    reloc::readers::GetObjectReader,
};
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(Default)]
pub(super) struct LocalPools {
    pub(super) stops: AtomicUsize,
}

s3lite_service_core::impl_hub_any!(LocalPools);

#[async_trait::async_trait]
impl PoolDecommissionControl for LocalPools {
    async fn decommission(&self, _ctx: &Ctx, _indices: &[i32]) -> Result<()> {
        panic!("stop rebalance only signals the local pool")
    }

    async fn decommission_cancel(&self, _ctx: &Ctx, _index: i32) -> Result<()> {
        panic!("stop rebalance only signals the local pool")
    }

    fn is_decommission_running(&self) -> bool {
        panic!("stop rebalance only signals the local pool")
    }

    async fn status(&self, _ctx: &Ctx, _index: i32) -> Result<PoolStatus> {
        panic!("stop rebalance only signals the local pool")
    }

    async fn reload_pool_meta(&self, _ctx: &Ctx) -> Result<()> {
        panic!("stop rebalance only signals the local pool")
    }
}

#[async_trait::async_trait]
impl PoolRebalanceControl for LocalPools {
    async fn init_rebalance_meta(&self, _ctx: &Ctx, _buckets: &[String]) -> Result<String> {
        panic!("stop rebalance only signals the local pool")
    }

    async fn is_rebalance_started(&self, _ctx: &Ctx) -> bool {
        panic!("stop rebalance only signals the local pool")
    }

    fn stop_rebalance(&self) -> Result<()> {
        self.stops.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }

    async fn save_rebalance_stats(&self, _ctx: &Ctx, _pool_idx: usize, _options: RebalSaveOpts) -> Result<()> {
        panic!("stop rebalance only signals the local pool")
    }

    async fn load_rebalance_meta(&self, _ctx: &Ctx) -> Result<()> {
        panic!("stop rebalance only signals the local pool")
    }
}

#[async_trait::async_trait]
impl PoolInventory for LocalPools {
    fn single_pool(&self) -> bool {
        panic!("stop rebalance only signals the local pool")
    }

    fn pool_count(&self) -> usize {
        panic!("stop rebalance only signals the local pool")
    }

    async fn storage_info(&self, _ctx: &Ctx, _metrics: bool) -> StorageInfo {
        panic!("stop rebalance only signals the local pool")
    }

    fn clear_upload_id(&self, _upload_id: &str) -> Result<()> {
        panic!("stop rebalance only signals the local pool")
    }

    fn locate_drive(&self, _drive_id: &str) -> Option<(i32, i32, i32)> {
        panic!("stop rebalance only signals the local pool")
    }
}

impl PoolRebalanceRunner for LocalPools {
    fn start_rebalance(&self) {
        panic!("stop rebalance only signals the local pool")
    }
}

#[async_trait::async_trait]
impl TierRemoteOwnership for LocalPools {
    async fn delete_tier_tuple(&self, _ctx: &Ctx, _bucket: &str, _object: &str, _tuple: TierRemoteTuple) -> Result<()> {
        panic!("stop rebalance only signals the local pool")
    }
}

#[async_trait::async_trait]
impl PoolsMaintenance for LocalPools {
    async fn delete_all(&self, _ctx: &Ctx, _bucket: &str, _prefix: &str) {
        panic!("stop rebalance only signals the local pool")
    }

    async fn sweep_purged_markers(&self, _ctx: &Ctx) {
        panic!("stop rebalance only signals the local pool")
    }

    async fn delete_bucket_on_peers(&self, _path: &str) {
        panic!("stop rebalance only signals the local pool")
    }

    async fn load_prefix_usage(
        &self,
        _ctx: &tokio_util::sync::CancellationToken,
        _bucket: &str,
    ) -> Result<std::collections::HashMap<String, u64>> {
        panic!("stop rebalance only signals the local pool")
    }
}

#[async_trait::async_trait]
impl BatchRotatePools for LocalPools {
    async fn batch_authoritative_version(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
        _object: &str,
        _version: ObjectInfo,
    ) -> Result<ObjectInfo> {
        panic!("stop rebalance only signals the local pool")
    }

    async fn batch_authoritative_read(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
        _object: &str,
        _version: ObjectInfo,
    ) -> Result<ObjectInfo> {
        panic!("stop rebalance only signals the local pool")
    }

    async fn batch_rotate_read(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
        _object: &str,
        _options: ObjectOptions,
    ) -> Result<Option<(ObjectInfo, i64)>> {
        panic!("stop rebalance only signals the local pool")
    }

    async fn open_pool_source(
        &self,
        _pool: usize,
        _bucket: &str,
        _object: &str,
        _options: ObjectOptions,
    ) -> Result<GetObjectReader> {
        panic!("stop rebalance only signals the local pool")
    }

    fn pool_is_moving(&self, _pool: usize) -> bool {
        panic!("stop rebalance only signals the local pool")
    }

    async fn copy_in_pool(
        &self,
        _pool: usize,
        _bucket: &str,
        _object: &str,
        _src_info: ObjectInfo,
        _src_opts: ObjectOptions,
        _dst_opts: ObjectOptions,
    ) -> Result<()> {
        panic!("stop rebalance only signals the local pool")
    }
}
