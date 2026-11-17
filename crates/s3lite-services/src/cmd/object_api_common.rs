//! PORT OF go-src/cmd/object-api-common.go (71 lines)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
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
pub const blockSizeV1: i64 = 10 * units::MIB;

// Buckets meta prefix (defined in s3lite-types, next to the other storage layout constants).
pub use s3lite_types::reloc::misc::bucketMetaPrefix;

// Deleted Buckets prefix.
pub const deletedBucketsPrefix: &str = ".deleted";

// ETag (hex encoded md5sum) of empty string.
pub const emptyETag: &str = "d41d8cd98f00b204e9800998ecf8427e";



// storageOpts lives in s3lite-erasure (the engine opens its drives through the environment hook).
pub use s3lite_erasure::env::storageOpts;
use s3lite_rpc_client::RpcClientHost;
use s3lite_xl_storage::host::XlStorageHost;

// Depending on the disk type network or local, initialize storage API.
/// What the drives of a node are opened with: the hosts of the local and the remote drives, the grid of the remote ones
/// and the system directory.
pub struct StorageHosts<'a> {
    pub rpc: Arc<dyn RpcClientHost>,
    pub xl: Arc<dyn XlStorageHost>,
    pub grid: &'a arc_swap::ArcSwapOption<crate::internal::grid::Manager>,
    pub sys: SysDirs,
}

/// The adapters behind `newStorageAPI` (the engine calls this through `EngineHost::new_storage_api`).
pub fn newStorageAPIImpl(endpoint: Endpoint, opts: storageOpts, hosts: StorageHosts<'_>) -> Result<Arc<dyn StorageAPI>> {
    if endpoint.IsLocal {
        let storage = newXLStorage(endpoint, opts.cleanUp, hosts.xl, hosts.sys)?;
        return Ok(newXLStorageDiskIDCheck(storage, opts.healthCheck));
    }

    let gm = hosts.grid.load();
    newStorageRESTClient(endpoint, opts.healthCheck, gm.as_deref().expect("grid manager not initialized"), hosts.rpc)
        .map(|c| Arc::new(c) as Arc<dyn StorageAPI>)
}

