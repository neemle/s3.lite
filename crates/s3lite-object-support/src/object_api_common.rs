//! PORT OF go-src/cmd/object-api-common.go (71 lines)
#![warn(unused_must_use)]

use s3lite_kernel::domain::kernel::units;

// Copyright (c) 2015-2021 MinIO, Inc.

// Block size used for all internal operations version 1.


// Buckets meta prefix (defined in s3lite-types, next to the other storage layout constants).
pub use s3lite_types::reloc::misc::BUCKET_META_PREFIX;





// storageOpts lives in s3lite-erasure (the engine opens its drives through the environment hook).
pub use s3lite_erasure::env::StorageOpts;
use s3lite_rpc_client::RpcClientHost;
use s3lite_xl_storage::host::XlStorageHost;



