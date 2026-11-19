//! PORT OF go-src/cmd/object-api-common.go (71 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use crate::domain::kernel::units;

// Copyright (c) 2015-2021 MinIO, Inc.

// Block size used for all internal operations version 1.

// TLDR..
// Not used anymore xl.meta captures the right blockSize
// so blockSizeV2 should be used for all future purposes.
// this value is kept here to calculate the max API
// requests based on RAM size for existing content.
pub(crate) const BLOCK_SIZE_V1: i64 = 10 * units::MIB;

// Buckets meta prefix (defined in s3lite-types, next to the other storage layout constants).
pub use s3lite_types::reloc::misc::BUCKET_META_PREFIX;

// Deleted Buckets prefix.
pub(crate) const DELETED_BUCKETS_PREFIX: &str = ".deleted";




// storageOpts lives in s3lite-erasure (the engine opens its drives through the environment hook).
pub use s3lite_erasure::env::StorageOpts;
use s3lite_rpc_client::RpcClientHost;
use s3lite_xl_storage::host::XlStorageHost;

// Depending on the disk type network or local, initialize storage API.
/// What the drives of a node are opened with: the hosts of the local and the remote drives, the grid of the remote ones
/// and the system directory.
pub(crate) struct StorageHosts<'a> {
    pub(crate) rpc: Arc<dyn RpcClientHost>,
    pub(crate) xl: Arc<dyn XlStorageHost>,
    pub(crate) grid: &'a arc_swap::ArcSwapOption<crate::internal::grid::Manager>,
    pub(crate) sys: SysDirs,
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

