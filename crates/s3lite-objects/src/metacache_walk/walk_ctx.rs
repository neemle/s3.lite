use crate::*;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use anyhow::{Error, Result};
use futures::TryFutureExt;
use s3lite_kernel::domain::kernel::objnames::SLASH_SEPARATOR;
use s3lite_metacache::cmd::new_metacache_writer;
use s3lite_types::cmd::StorageError;
use s3lite_xl_storage::cmd::{XlStorage, check_access, convert_access_error};
use s3lite_ctx::Ctx;
use s3lite_types::reloc::erasure::WalkDirOptions;
use crate::metacache_walk::walk_dir_state::WalkDirState;

pub fn walk_ctx_err(ctx: &Ctx) -> Error {
    anyhow::Error::from(ctx.err().unwrap_or(s3lite_ctx::CtxError::Canceled))
}

// The name an object found at the root of a listing is reported under.
pub(super) fn root_object_name(current: &str, entry: &str, file_name: &str) -> String {
    let name = entry.strip_suffix(file_name).unwrap_or(entry);
    let name = name.strip_suffix(SLASH_SEPARATOR).unwrap_or(name);
    path_join(&[current, name])
}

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
    // defer xioutil.SafeClose(out) -- out is closed when the walk state is dropped.
    // stream() answers an error only for a writer that was already closed, and this one was built a few lines
    // above: the error has no source here, so it is not unwound by a branch of its own but travels on as the
    // result of the walk, where close() leaves a writer that never opened as it is.
    let walked = cache_writer
        .stream()
        .and_then(|out| async { WalkDirState::new(storage, ctx, &options, out, volume_dir).walk().await })
        .await;
    // A stream that could not be delivered is an error of the walk, whatever the walk itself found.
    let closed = cache_writer.close().await;
    walked.and(closed)
}

// `impl storageRESTClient { WalkDir }` lives in s3lite-rpc-client (cmd::storage_rest_client): the client half of the walk.
