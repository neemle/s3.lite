use s3lite_kernel::domain::kernel::pathjoin::path_join;
use crate::xl_storage_host::RootXlStorageHost;
use s3lite_kernel::domain::kernel::objnames::SLASH_PATH_SEPARATOR;
use s3lite_metacache::cmd::metacache_set::metacache_prefix_for_id;
use s3lite_service_core::cmd::{buckets, cfg};
use s3lite_sysio::fsmode::FileMode;
use s3lite_types::cmd::storage_errors::{StorageError, os_err_to_file_err};
use s3lite_types::reloc::misc::{BUCKET_META_PREFIX, must_get_uuid};
use s3lite_xl_storage::cmd::{read_dir_fn, rename_all};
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
use crate::domain::kernel::pathx;
use anyhow::anyhow;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_service_core::prelude::Result;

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
