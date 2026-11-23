//! Narrow ports of the erasure server pools (DOS-104): what the admin API, the peer handlers and the background loops ask of the pool layer without naming it.
#![warn(unused_must_use)]
use anyhow::{Error, Result};
use async_trait::async_trait;
use crate::cmd::app_state::infra;
use crate::cmd::pools_types::{PoolStatus, RebalSaveOpts, TierRemoteTuple};
use s3lite_host_ports::hub_any::HubAny;
use s3lite_metacache::cmd::{MetaCacheEntriesSorted, MetaCacheEntry};
use s3lite_metacache::cmd::metacache_set::ListPathOptions;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_types::cmd::{ObjectInfo, StorageInfo};
use s3lite_types::reloc::readers::GetObjectReader;
use std::sync::Arc;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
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

/// Removes every version of an object once the callers have agreed on what is deleted (the delete-all-versions request).
#[async_trait::async_trait]
pub trait PoolDeleteAllVersions: Send + Sync {
    async fn delete_all_versions(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo>;
}

/// The listing over the pools: the merged walk of the listing caches and the resolution of one group of entries.
#[async_trait::async_trait]
pub trait PoolListing: Send + Sync {
    async fn list_path(&self, ctx: &Ctx, options: &mut ListPathOptions) -> (MetaCacheEntriesSorted, Option<Error>);
    async fn resolve_listing_group(&self, ctx: &Ctx, bucket: &str, group: Vec<MetaCacheEntry>) -> Result<Option<MetaCacheEntry>>;
}

/// How many pools there are and what they store.
#[async_trait::async_trait]
pub trait PoolInventory: Send + Sync {
    fn single_pool(&self) -> bool;
    /// The number of pools.
    fn pool_count(&self) -> usize;
    async fn storage_info(&self, ctx: &Ctx, metrics: bool) -> StorageInfo;
    fn clear_upload_id(&self, upload_id: &str) -> Result<()>;
    /// The pool, set and drive index of the drive with the given id, when it is in the pools.
    fn locate_drive(&self, drive_id: &str) -> Option<(i32, i32, i32)>;
}

/// Run the rebalance loop in the background (what the peer handler does when the leader asks to start it).
pub trait PoolRebalanceRunner: Send + Sync {
    fn start_rebalance(&self);
}

/// Everything the hub offers, as the one object the process state holds; consumers upcast it to the narrow trait they need.
pub trait PoolAdministrationHandle: PoolRebalanceRunner + PoolDecommissionControl + PoolRebalanceControl + PoolInventory + Send + Sync {}

impl<T: PoolRebalanceRunner + PoolDecommissionControl + PoolRebalanceControl + PoolInventory + Send + Sync> PoolAdministrationHandle for T {}

/// Removing the remote object of a tier journal entry or of an expired free version, after the ownership check.
#[async_trait::async_trait]
pub trait TierRemoteOwnership: Send + Sync {
    async fn delete_tier_tuple(&self, ctx: &Ctx, bucket: &str, object: &str, tuple: TierRemoteTuple) -> Result<()>;
}

/// Maintenance the scanner and the listing host ask of the pool layer.
#[async_trait::async_trait]
pub trait PoolsMaintenance: Send + Sync {
    /// Removes `prefix` of `bucket` from every pool.
    async fn delete_all(&self, ctx: &Ctx, bucket: &str, prefix: &str);
    /// Sweeps the purge records of the delete markers that every pool has finished.
    async fn sweep_purged_markers(&self, ctx: &Ctx);
    /// Deletes the bucket path on every peer (the answer is ignored).
    async fn delete_bucket_on_peers(&self, path: &str);
    /// The usage of the prefixes of a bucket, from the usage caches of the sets of all pools.
    async fn load_prefix_usage(&self, ctx: &tokio_util::sync::CancellationToken, bucket: &str) -> Result<std::collections::HashMap<String, u64>>;
}

/// What the batch key rotation asks of the pool layer when there are several pools: the copy of a version in each pool, the
/// pool states, and the rewrite in the pool that holds the copy that was read.
#[async_trait::async_trait]
pub trait BatchRotatePools: Send + Sync {
    /// The version as all its copies describe it (the merged copy carries the newest object lock and tags); `version` itself with a single pool.
    async fn batch_authoritative_version(&self, ctx: &Ctx, bucket: &str, object: &str, version: ObjectInfo) -> Result<ObjectInfo>;
    /// The same for a version opened for reading; takes the read lock of the object itself.
    async fn batch_authoritative_read(&self, ctx: &Ctx, bucket: &str, object: &str, version: ObjectInfo) -> Result<ObjectInfo>;
    /// The version a rotation rewrites and the pool of the copy that was read; none with a single pool.
    async fn batch_rotate_read(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<Option<(ObjectInfo, i64)>>;
    /// Opens the copy of the version in `pool`.
    async fn open_pool_source(&self, pool: usize, bucket: &str, object: &str, options: ObjectOptions) -> Result<GetObjectReader>;
    /// Is a decommission or a rebalance moving the pool.
    fn pool_is_moving(&self, pool: usize) -> bool;
    /// Rewrites the copy in `pool` (the pool layer would route it by the latest version of the key).
    async fn copy_in_pool(&self, pool: usize, bucket: &str, object: &str, src_info: ObjectInfo, src_opts: ObjectOptions, dst_opts: ObjectOptions) -> Result<()>;
}

/// The background work of the pool layer that the administration crate runs for it (installed when the pools are built).
#[async_trait::async_trait]
pub trait PoolBackground: Send + Sync {
    /// Starts the heal of drives that were replaced.
    async fn start_auto_heal(&self);
    /// Restarts the decommission routine of a pool whose decommission was running when the node stopped.
    async fn restart_decommission(&self, ctx: &Ctx, pool_index: usize);
}

/// Everything the administration crate gives the pool layer: its background work, the decommission and the rebalance.
pub trait PoolEngine: PoolBackground + PoolDecommissionControl + PoolRebalanceControl + PoolRebalanceRunner + PoolDeleteAllVersions + PoolListing + Send + Sync {}

impl<T: PoolBackground + PoolDecommissionControl + PoolRebalanceControl + PoolRebalanceRunner + PoolDeleteAllVersions + PoolListing + Send + Sync> PoolEngine for T {}

/// Everything the pool layer offers its consumers, as the one object the process state holds (`app.infra.pools`).
pub trait PoolsHandle: HubAny + PoolAdministrationHandle + TierRemoteOwnership + PoolsMaintenance + BatchRotatePools + Send + Sync {}

impl<T: HubAny + PoolAdministrationHandle + TierRemoteOwnership + PoolsMaintenance + BatchRotatePools + Send + Sync> PoolsHandle for T {}

/// The pool layer of the process, when the object layer is the pooled one (the typed answer to Go's `.(*erasureServerPools)`).
pub fn pool_layer(infra: &InfraState) -> Option<Arc<dyn PoolsHandle>> {
    infra.pools.clone()
}
