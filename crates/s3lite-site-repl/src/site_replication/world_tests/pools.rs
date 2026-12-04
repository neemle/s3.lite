//! The pool layer of a process, as far as site replication asks of it: the deletion of a bucket path on the peers of the
//! cluster is recorded, nothing else is asked.
use anyhow::Result;
use async_trait::async_trait;
use parking_lot::Mutex;
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::ObjectOptions;
use s3lite_service_core::cmd::{
    BatchRotatePools, PoolDecommissionControl, PoolInventory, PoolRebalanceControl, PoolRebalanceRunner, PoolStatus, PoolsMaintenance,
    RebalSaveOpts, TierRemoteOwnership, TierRemoteTuple,
};
use s3lite_types::cmd::{ObjectInfo, StorageInfo};
use s3lite_types::reloc::readers::GetObjectReader;
use std::collections::HashMap;
use tokio_util::sync::CancellationToken;

/// The paths the pool layer was asked to delete on the peers of the cluster, in order.
#[derive(Default)]
pub(crate) struct RecordingPools {
    pub(crate) deleted_on_peers: Mutex<Vec<String>>,
}

s3lite_service_core::impl_hub_any!(RecordingPools);

#[async_trait]
impl PoolsMaintenance for RecordingPools {
    async fn delete_all(&self, _: &Ctx, _: &str, _: &str) {
        unreachable!("site replication removes no prefix from the pools")
    }

    async fn sweep_purged_markers(&self, _: &Ctx) {
        unreachable!("site replication sweeps no purge record")
    }

    async fn delete_bucket_on_peers(&self, path: &str) {
        self.deleted_on_peers.lock().push(path.to_string());
    }

    async fn load_prefix_usage(&self, _: &CancellationToken, _: &str) -> Result<HashMap<String, u64>> {
        unreachable!("site replication reads no usage")
    }
}

#[async_trait]
impl PoolInventory for RecordingPools {
    fn single_pool(&self) -> bool {
        unreachable!("site replication does not ask how many pools there are")
    }

    fn pool_count(&self) -> usize {
        unreachable!("site replication does not ask how many pools there are")
    }

    async fn storage_info(&self, _: &Ctx, _: bool) -> StorageInfo {
        unreachable!("site replication reads no storage info")
    }

    fn clear_upload_id(&self, _: &str) -> Result<()> {
        unreachable!("site replication clears no upload")
    }

    fn locate_drive(&self, _: &str) -> Option<(i32, i32, i32)> {
        unreachable!("site replication locates no drive")
    }
}

#[async_trait]
impl PoolRebalanceControl for RecordingPools {
    async fn init_rebalance_meta(&self, _: &Ctx, _: &[String]) -> Result<String> {
        unreachable!("site replication starts no rebalance")
    }

    async fn is_rebalance_started(&self, _: &Ctx) -> bool {
        unreachable!("site replication starts no rebalance")
    }

    fn stop_rebalance(&self) -> Result<()> {
        unreachable!("site replication stops no rebalance")
    }

    async fn save_rebalance_stats(&self, _: &Ctx, _: usize, _: RebalSaveOpts) -> Result<()> {
        unreachable!("site replication saves no rebalance stats")
    }

    async fn load_rebalance_meta(&self, _: &Ctx) -> Result<()> {
        unreachable!("site replication loads no rebalance meta")
    }
}

impl PoolRebalanceRunner for RecordingPools {
    fn start_rebalance(&self) {
        unreachable!("site replication starts no rebalance")
    }
}

#[async_trait]
impl PoolDecommissionControl for RecordingPools {
    async fn decommission(&self, _: &Ctx, _: &[i32]) -> Result<()> {
        unreachable!("site replication decommissions no pool")
    }

    async fn decommission_cancel(&self, _: &Ctx, _: i32) -> Result<()> {
        unreachable!("site replication decommissions no pool")
    }

    fn is_decommission_running(&self) -> bool {
        unreachable!("site replication decommissions no pool")
    }

    async fn status(&self, _: &Ctx, _: i32) -> Result<PoolStatus> {
        unreachable!("site replication reads no pool status")
    }

    async fn reload_pool_meta(&self, _: &Ctx) -> Result<()> {
        unreachable!("site replication reloads no pool meta")
    }
}

#[async_trait]
impl TierRemoteOwnership for RecordingPools {
    async fn delete_tier_tuple(&self, _: &Ctx, _: &str, _: &str, _: TierRemoteTuple) -> Result<()> {
        unreachable!("site replication deletes no tier object")
    }
}

#[async_trait]
impl BatchRotatePools for RecordingPools {
    async fn batch_authoritative_version(&self, _: &Ctx, _: &str, _: &str, _: ObjectInfo) -> Result<ObjectInfo> {
        unreachable!("site replication rotates no key")
    }

    async fn batch_authoritative_read(&self, _: &Ctx, _: &str, _: &str, _: ObjectInfo) -> Result<ObjectInfo> {
        unreachable!("site replication rotates no key")
    }

    async fn batch_rotate_read(&self, _: &Ctx, _: &str, _: &str, _: ObjectOptions) -> Result<Option<(ObjectInfo, i64)>> {
        unreachable!("site replication rotates no key")
    }

    async fn open_pool_source(&self, _: usize, _: &str, _: &str, _: ObjectOptions) -> Result<GetObjectReader> {
        unreachable!("site replication rotates no key")
    }

    fn pool_is_moving(&self, _: usize) -> bool {
        unreachable!("site replication rotates no key")
    }

    async fn copy_in_pool(&self, _: usize, _: &str, _: &str, _: ObjectInfo, _: ObjectOptions, _: ObjectOptions) -> Result<()> {
        unreachable!("site replication rotates no key")
    }
}
