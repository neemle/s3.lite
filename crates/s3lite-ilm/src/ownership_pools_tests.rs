use crate::cmd::{
    BatchRotatePools, GetObjectReader, ObjectInfo, ObjectOptions, PoolDecommissionControl, PoolInventory,
    PoolRebalanceControl, PoolRebalanceRunner, PoolStatus, PoolsMaintenance, RebalSaveOpts, StorageInfo,
    TierRemoteOwnership, TierRemoteTuple,
};
use anyhow::Result;
use async_trait::async_trait;
use s3lite_ctx::Ctx;
use std::collections::HashMap;
use std::sync::Mutex;
use std::collections::VecDeque;
use tokio_util::sync::CancellationToken;

#[derive(Default)]
pub(crate) struct OwnershipPools {
    pub(crate) deleted: Mutex<Vec<(String, String, TierRemoteTuple)>>,
    pub(crate) replies: Mutex<VecDeque<Result<()>>>,
}

s3lite_service_core::impl_hub_any!(OwnershipPools);

#[async_trait]
impl PoolsMaintenance for OwnershipPools {
    async fn delete_all(&self, _: &Ctx, _: &str, _: &str) { unreachable!() }
    async fn delete_bucket_on_peers(&self, _: &str) { unreachable!() }

    async fn sweep_purged_markers(&self, _: &Ctx) { unreachable!() }
    async fn load_prefix_usage(&self, _: &CancellationToken, _: &str) -> Result<HashMap<String, u64>> {
        unreachable!()
    }
}

#[async_trait]
impl PoolInventory for OwnershipPools {
    fn single_pool(&self) -> bool { unreachable!() }
    fn pool_count(&self) -> usize { unreachable!() }
    async fn storage_info(&self, _: &Ctx, _: bool) -> StorageInfo { unreachable!() }
    fn clear_upload_id(&self, _: &str) -> Result<()> { unreachable!() }
    fn locate_drive(&self, _: &str) -> Option<(i32, i32, i32)> { unreachable!() }
}

#[async_trait]
impl PoolRebalanceControl for OwnershipPools {
    async fn init_rebalance_meta(&self, _: &Ctx, _: &[String]) -> Result<String> { unreachable!() }
    async fn is_rebalance_started(&self, _: &Ctx) -> bool { unreachable!() }
    fn stop_rebalance(&self) -> Result<()> { unreachable!() }
    async fn save_rebalance_stats(&self, _: &Ctx, _: usize, _: RebalSaveOpts) -> Result<()> { unreachable!() }
    async fn load_rebalance_meta(&self, _: &Ctx) -> Result<()> { unreachable!() }
}

impl PoolRebalanceRunner for OwnershipPools {
    fn start_rebalance(&self) { unreachable!() }
}

#[async_trait]
impl PoolDecommissionControl for OwnershipPools {
    async fn decommission(&self, _: &Ctx, _: &[i32]) -> Result<()> { unreachable!() }
    async fn decommission_cancel(&self, _: &Ctx, _: i32) -> Result<()> { unreachable!() }
    fn is_decommission_running(&self) -> bool { unreachable!() }
    async fn status(&self, _: &Ctx, _: i32) -> Result<PoolStatus> { unreachable!() }
    async fn reload_pool_meta(&self, _: &Ctx) -> Result<()> { unreachable!() }
}

#[async_trait]
impl TierRemoteOwnership for OwnershipPools {
    async fn delete_tier_tuple(&self, _: &Ctx, bucket: &str, key: &str, remote: TierRemoteTuple) -> Result<()> {
        self.deleted.lock().unwrap().push((bucket.into(), key.into(), remote));
        self.replies.lock().unwrap().pop_front().unwrap_or(Ok(()))
    }
}

#[async_trait]
impl BatchRotatePools for OwnershipPools {
    async fn batch_authoritative_version(&self, _: &Ctx, _: &str, _: &str, _: ObjectInfo) -> Result<ObjectInfo> {
        unreachable!()
    }

    async fn batch_authoritative_read(&self, _: &Ctx, _: &str, _: &str, _: ObjectInfo) -> Result<ObjectInfo> {
        unreachable!()
    }

    async fn batch_rotate_read(&self, _: &Ctx, _: &str, _: &str, _: ObjectOptions)
        -> Result<Option<(ObjectInfo, i64)>> {
        unreachable!()
    }

    async fn open_pool_source(&self, _: usize, _: &str, _: &str, _: ObjectOptions) -> Result<GetObjectReader> {
        unreachable!()
    }

    fn pool_is_moving(&self, _: usize) -> bool { unreachable!() }

    async fn copy_in_pool(&self, _: usize, _: &str, _: &str, _: ObjectInfo, _: ObjectOptions, _: ObjectOptions)
        -> Result<()> {
        unreachable!()
    }
}
