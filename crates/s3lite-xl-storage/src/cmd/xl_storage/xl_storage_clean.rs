use crate::internal::ioutil as xioutil;
use s3lite_time::Timestamp;
use crate::cmd::os_instrumented::{
    check_access, fdatasync, lstat, mod_time, open_file, open_file_direct_io, remove_entries,
    rename,
};
use crate::cmd::os_reliable::{make_all_directories, open_file_all, remove_directory_tree, rename_all};
use crate::host::{NsScanRequest, WalkDirWriter, XlStorageHost};
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use s3lite_kernel::domain::kernel::objnames::{
    SLASH_PATH_SEPARATOR, SLASH_SEPARATOR, encode_dir_object, has_bad_path_component, has_suffix,
    retain_slash,
};
use s3lite_sysio::fsmode::FileMode;
use s3lite_types::cmd::{
    CHECK_PART_FILE_CORRUPT, CHECK_PART_FILE_NOT_FOUND, CHECK_PART_SUCCESS, CHECK_PART_UNKNOWN,
    CHECK_PART_VOLUME_NOT_FOUND, CheckPartsResp, DeleteOptions, DiskInfo, DiskInfoOptions,
    FileInfo, FileInfoOpts, FileInfoVersions, LEGACY_DATA_DIR, META_DATA_READ_DEFAULT,
    ObjectPartInfo, RawFileInfo, RenameDataResp, RenameOptions, StatInfo, UpdateMetadataOpts,
    VolInfo, XL_STORAGE_FORMAT_FILE_V1, XlMetaV1Object, XlMetaV2, get_file_info,
    is_sys_err_cross_device, is_sys_err_invalid_arg, is_sys_err_io, is_sys_err_is_dir,
    is_sys_err_no_space, is_sys_err_not_dir, is_sys_err_not_empty, is_sys_err_path_not_found,
    is_sys_err_too_long, is_sys_err_too_many_files, is_xl2_v1_format, meta_data_pool_get,
    meta_data_pool_put, os_is_not_exist, os_is_permission, read_xl_meta_no_data,
};
use s3lite_types::cmd::endpoint::Endpoint;
use s3lite_types::cmd::storage_errors::{StorageError, os_err_to_file_err};
use s3lite_types::domain::types::typed_errors::{PeerError, RequestError};
use crate::prelude::{Error, Result};
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use std::sync::{Arc, LazyLock};
use std::sync::atomic::{AtomicI32, Ordering};
use tokio::sync::mpsc;
use s3lite_ctx::Ctx;
use crate::domain::kernel::{pathx, units};
use crate::internal::{cachevalue, disk, logger};
use s3lite_types::reloc::xl_consts::{NULL_VERSION_ID, ReadOptions, XL_STORAGE_FORMAT_FILE};
use crate::cmd::xl_storage_noatime_supported::{READ_MODE, WRITE_MODE};
use crate::format_identity::{DiskFormat, disk_format_index_of};
use crate::support::{bug_log_if, context_canceled, internal_log_if, storage_log_once_if};
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_ports::cmd::healing_tracker::{HEALING_TRACKER_FILENAME, HealingTracker, new_healing_tracker};
use s3lite_types::domain::types::format_meta::FORMAT_CONFIG_FILE;
use s3lite_types::reloc::misc::{BUCKET_META_PREFIX, must_get_uuid};
use anyhow::anyhow;
use std::time::Duration;
use s3lite_sysio::fsops;
use s3lite_sysio::fsops::oflag;
use s3lite_types::reloc::erasure::{
    BitrotAlgorithm, BitrotStreamSpec, BitrotVerifier, WalkDirOptions, bitrot_verify,
    conv_part_err_to_int,
};
use s3lite_types::reloc::usage_cache::DataUsageCache;
use crate::cmd::os_readdir_common::read_dir;
use crate::cmd::xl_storage_disk_id_check::{disk_health_check_ok, disk_health_reader, disk_health_writer};
use crate::cmd::os_unix::{global_sync, list_entries, read_dir_fn};
use s3lite_ports::ports::storage::{FileSlice, RenameMove, StoragePath, VersionLoc};
use s3lite_logger::internal::logger::ReqInfoPtr;
use std::collections::HashSet;
use uuid::Uuid;
use crate::cmd::xl_storage::error_glob::{abandoned_base_dir, stale_inline_entries};
use crate::cmd::xl_storage::xl_storage::XlStorage;

impl XlStorage {
// CleanAbandonedData will read metadata of the object on disk
    // and delete any data directories and inline data that isn't referenced in metadata.
    // Metadata itself is not modified, only inline data.
    pub(crate) async fn clean_abandoned_data(&self, ctx: &Ctx, volume: &str, path: &str) -> Result<()> {
        if volume == "" || path == "" {
            return Ok(()); // Ignore
        }

        let volume_dir = self.get_vol_dir(volume)?;
        let meta_path = pathx::join(&[abandoned_base_dir(&volume_dir, path).as_str(), XL_STORAGE_FORMAT_FILE]);
        let buffer = self.read_all_data(ctx, volume, &volume_dir, &meta_path).await?;
        // defer metaDataPoolPut(buf)

        if !is_xl2_v1_format(&buffer) {
            return Ok(());
        }
        let mut xl = XlMetaV2::with_settings(self.host.xl_meta_settings());
        xl.load_or_convert(&buffer)?;
        let want_dirs = self.delete_stray_data_dirs(ctx, &volume_dir, path, &xl).await?;

        // Do the same for inline data
        let stale_inline = stale_inline_entries(&xl, &want_dirs)?;

        // Nothing to delete
        if stale_inline.is_empty() {
            return Ok(());
        }

        // Delete excessive inline entries.
        let dir_refs: Vec<&str> = stale_inline.iter().map(std::string::String::as_str).collect();
        if xl.data.remove(&dir_refs)
            && let Ok(new_buf) = xl.append_to(meta_data_pool_get()) {
                // defer metaDataPoolPut(newBuf)
                // NOTE: Go writes `buf` (not newBuf) here; kept 1:1.
                let result = self.write_all(ctx, volume, &path_join(&[path, XL_STORAGE_FORMAT_FILE]), buffer.clone()).await;
                meta_data_pool_put(new_buf);
                meta_data_pool_put(buffer);
                return result;
            }
        meta_data_pool_put(buffer);
        Ok(())
    }

/// deleteStrayDataDirs deletes the UUID-named directories of an object that its metadata does not reference and
    /// returns the data directories the metadata does reference.
    pub(super) async fn delete_stray_data_dirs(&self, ctx: &Ctx, volume_dir: &str, path: &str, xl: &XlMetaV2) -> Result<Vec<String>> {
        let base_dir = abandoned_base_dir(volume_dir, path);
        let mut found_dirs: HashSet<String> = HashSet::with_capacity(xl.versions.len());
        read_dir_fn(&*self.host, &base_dir, |name: String, typ: FileMode| -> Result<()> {
            if !typ.is_dir() {
                return Ok(());
            }
            // See if directory has a UUID name.
            let base = pathx::base(&name);
            if Uuid::parse_str(&base).is_ok() {
                found_dirs.insert(base);
            }
            Ok(())
        })?;
        let want_dirs = xl.get_data_dirs()?;

        // Delete all directories we expect to be there.
        for directory in want_dirs.iter() {
            found_dirs.remove(directory);
        }

        // Delete excessive directories.
        // Do not abort on context errors.
        for directory in found_dirs.iter() {
            let to_remove = path_join(&[volume_dir, path, &(directory.clone() + SLASH_SEPARATOR)]);
            let error = self.delete_file(volume_dir, &to_remove, true, true).await;
            disk_health_check_ok(ctx, error.as_ref().err());
            error?;
        }
        Ok(want_dirs)
    }
}
