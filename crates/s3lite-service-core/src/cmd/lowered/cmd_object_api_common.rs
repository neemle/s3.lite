//! Items lowered out of `cmd/object_api_common` so that the crates form a DAG (services split, phase A).

use s3lite_ports::ports::storage::StorageAPI;
use std::sync::Arc;
use s3lite_types::cmd::Endpoint;
use anyhow::Result;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use anyhow::anyhow;
use s3lite_rpc_client::cmd::new_storage_rest_client;
use s3lite_xl_storage::cmd::new_xl_storage;
use s3lite_xl_storage::cmd::new_xl_storage_disk_id_check;
use s3lite_kernel::domain::kernel::units;
// Buckets meta prefix (defined in s3lite-types, next to the other storage layout constants).
pub use s3lite_types::reloc::misc::BUCKET_META_PREFIX;
// storageOpts lives in s3lite-erasure (the engine opens its drives through the environment hook).
pub use s3lite_erasure::env::StorageOpts;
use s3lite_rpc_client::RpcClientHost;
use s3lite_xl_storage::host::XlStorageHost;

// TLDR..
// Not used anymore xl.meta captures the right blockSize
// so blockSizeV2 should be used for all future purposes.
// this value is kept here to calculate the max API
// requests based on RAM size for existing content.
pub(crate) const BLOCK_SIZE_V1: i64 = 10 * units::MIB;

// Deleted Buckets prefix.
pub(crate) const DELETED_BUCKETS_PREFIX: &str = ".deleted";

// Depending on the disk type network or local, initialize storage API.
/// What the drives of a node are opened with: the hosts of the local and the remote drives, the grid of the remote ones
/// and the system directory.
pub(crate) struct StorageHosts<'a> {
    pub rpc: Arc<dyn RpcClientHost>,
    pub xl: Arc<dyn XlStorageHost>,
    pub grid: &'a arc_swap::ArcSwapOption<s3lite_grid::internal::grid::Manager>,
    pub sys: SysDirs,
}

/// The adapters behind `newStorageAPI` (the engine calls this through `EngineHost::new_storage_api`).
pub(crate) fn new_storage_api_impl(endpoint: Endpoint, options: StorageOpts, hosts: StorageHosts<'_>) -> Result<Arc<dyn StorageAPI>> {
    if endpoint.is_local {
        let storage = new_xl_storage(endpoint, options.clean_up, hosts.xl, hosts.sys)?;
        return Ok(new_xl_storage_disk_id_check(storage, options.health_check));
    }

    // The grid is up before the first remote drive is opened.
    let manager = hosts.grid.load_full().ok_or_else(|| anyhow!("grid manager not initialized"))?;
    let client = new_storage_rest_client(endpoint, options.health_check, &manager, hosts.rpc)?;
    Ok(Arc::new(client))
}
