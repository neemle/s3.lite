use anyhow::anyhow;
use s3lite_erasure::cmd::ReadAt;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_xl_storage::host::WalkDirWriter;
use base64::Engine as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_erasure::prelude::Type as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_metacache::prelude::Type as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_ports::prelude::Type as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_service_core::cmd::Type as _;
use s3lite_service_core::internal::logger::ReqInfoPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::Store as _;
use s3lite_service_core::prelude::Type as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_types::prelude::Type as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_xl_storage::prelude::Type as _;
use anyhow::Result;
use s3lite_types::cmd::StorageError;
use s3lite_types::reloc::erasure::WalkDirOptions;
use crate::cmd::WalkDirState;
use s3lite_xl_storage::cmd::XlStorage;
use s3lite_xl_storage::cmd::check_access;
use s3lite_xl_storage::cmd::convert_access_error;
use s3lite_metacache::cmd::new_metacache_writer;
use s3lite_ctx::Ctx;

// WalkDir will traverse a directory and return all entries found.
// On success a sorted meta cache stream will be returned.
// Metadata has data stripped, if any.
// The function tries to quit as fast as the context is canceled to avoid further drive IO
//
// `xlStorage::WalkDir` belongs to the drive crate (s3lite-xl-storage) and forwards here through `XlStorageHost::walk_dir`
// (`RootXlStorageHost`); this function is the walker the engine provides.
pub async fn xl_storage_walk_dir(storage: &XlStorage, ctx: &Ctx, options: WalkDirOptions, writer: WalkDirWriter) -> Result<()> {
    // Verify if volume is valid and it exists.
    let volume_dir = storage.get_vol_dir(&options.bucket)?;

    if !storage.skip_access_checks(&options.bucket) {
        // Stat a volume entry.
        if let Err(err) = check_access(&*storage.host, &volume_dir) {
            return Err(convert_access_error(err, StorageError::VolumeAccessDenied));
        }
    }

    // Use a small block size to start sending quickly
    let mut cache_writer = new_metacache_writer(writer, 16 << 10);
    cache_writer.reuse_blocks = true; // We are not sharing results, so reuse buffers.
    // defer w.Close()
    let out = match cache_writer.stream().await {
        Ok(out) => out,
        Err(err) => {
            let _ = cache_writer.close().await;
            return Err(err);
        }
    };
    // defer xioutil.SafeClose(out) -- out is closed when the walk state is dropped.
    let walked = WalkDirState::new(storage, ctx, &options, out, volume_dir).walk().await;
    // A stream that could not be delivered is an error of the walk, whatever the walk itself found.
    let closed = cache_writer.close().await;
    walked.and(closed)
}

// `impl storageRESTClient { WalkDir }` lives in s3lite-rpc-client (cmd::storage_rest_client): the client half of the walk.
