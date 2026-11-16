//! PORT OF go-src/cmd/object-api-common.go (71 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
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

// Block size used in erasure coding version 2.
pub const blockSizeV2: i64 = 1 * units::MIB;

// Buckets meta prefix (defined in s3lite-types, next to the other storage layout constants).
pub use s3lite_types::reloc::misc::bucketMetaPrefix;

// Deleted Buckets prefix.
pub const deletedBucketsPrefix: &str = ".deleted";

// ETag (hex encoded md5sum) of empty string.
pub const emptyETag: &str = "d41d8cd98f00b204e9800998ecf8427e";

// Global object layer mutex, used for safely updating object layer.
pub static globalObjLayerMutex: parking_lot::RwLock<()> = parking_lot::RwLock::new(());

// Global object layer, only accessed by globalObjectAPI.
pub static globalObjectAPI: once_cell::sync::Lazy<parking_lot::RwLock<Option<Arc<dyn ObjectLayer>>>> =
    once_cell::sync::Lazy::new(|| parking_lot::RwLock::new(None));

// storageOpts lives in s3lite-erasure (the engine opens its drives through the environment hook).
pub use s3lite_erasure::env::storageOpts;

// Depending on the disk type network or local, initialize storage API.
/// The adapters behind `newStorageAPI` (the engine calls this through `EngineEnv::new_storage_api`).
pub fn newStorageAPIImpl(endpoint: Endpoint, opts: storageOpts) -> Result<Arc<dyn StorageAPI>> {
    if endpoint.IsLocal {
        let storage = newXLStorage(endpoint, opts.cleanUp)?;
        return Ok(newXLStorageDiskIDCheck(storage, opts.healthCheck));
    }

    let gm = globalGrid.load();
    newStorageRESTClient(endpoint, opts.healthCheck, gm.as_deref().expect("grid manager not initialized"))
        .map(|c| Arc::new(c) as Arc<dyn StorageAPI>)
}

pub fn newStorageAPI(endpoint: Endpoint, opts: storageOpts) -> Result<Arc<dyn StorageAPI>> {
    newStorageAPIImpl(endpoint, opts)
}
