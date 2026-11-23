use s3lite_kernel::domain::kernel::pathjoin::path_join;
use super::*;
use crate::domain::kernel::pathx;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use crate::internal::grid;
use futures::future::BoxFuture;
use std::ops::ControlFlow;

pub fn rename_all_bucket_metacache(host: RootXlStorageHost, ep_path: &str, sys_dirs: &SysDirs) -> Result<()> {
    // Rename all previous listing caches of the buckets (`<bucket>/.metacache` below the meta directory)
    // to the trash directory for deletion.
    read_dir_fn(&host, &path_join(&[ep_path, sys_dirs.meta(), BUCKET_META_PREFIX]), |name: String, typ: FileMode| -> Result<()> {
        if typ != FileMode::DIR {
            return Ok(());
        }
        trash_bucket_metacache(&host, ep_path, sys_dirs, &name)
    })
}

// Moves the listing caches of one bucket of a drive to the trash directory, to be deleted there.
pub fn trash_bucket_metacache(host: &RootXlStorageHost, ep_path: &str, sys_dirs: &SysDirs, bucket: &str) -> Result<()> {
    let tmp_metacache_old = pathx::join(&[ep_path, sys_dirs.trash(), &must_get_uuid()]);
    let Err(error) = rename_all(host, &path_join(&[ep_path, sys_dirs.meta(), &metacache_prefix_for_id(bucket, SLASH_PATH_SEPARATOR)]), &tmp_metacache_old, ep_path) else {
        return Ok(());
    };
    if s3lite_errkit::has(&error, &StorageError::FileNotFound) {
        return Ok(());
    }
    Err(anyhow!(
        "unable to rename ({} -> {}) {}",
        path_join(&[ep_path, &(sys_dirs.meta().to_string() + &metacache_prefix_for_id(sys_dirs.meta(), SLASH_PATH_SEPARATOR))]),
        tmp_metacache_old,
        os_err_to_file_err(error).map_or_else(|| "<nil>".to_string(), |file_error| file_error.to_string())
    ))
}

#[cfg(test)]
#[path = "metacache_trash_tests.rs"]
mod tests;
