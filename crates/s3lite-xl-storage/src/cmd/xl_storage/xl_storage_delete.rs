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
use crate::cmd::xl_storage::format_xl::check_path_length;
use crate::cmd::xl_storage::err_error::delete_file_error;
use crate::cmd::xl_storage::xl_storage::XlStorage;
use crate::cmd::xl_storage::part_check::PartCheck;

impl XlStorage {
/// checkPartLstatError classifies why the part file could not be stat'ed.
    pub(super) fn check_part_lstat_error(&self, check: &PartCheck<'_>, err: Error) -> i32 {
        // Stat a volume entry.
        if os_is_not_exist(&err) && !check.skip_access_check && let Err(verr) = check_access(&*self.host, check.volume_dir) {
            return if os_is_not_exist(&verr) { CHECK_PART_VOLUME_NOT_FOUND } else { CHECK_PART_UNKNOWN };
        }
        match os_err_to_file_err(Some(err)) {
            Some(error) if s3lite_errkit::has(&error, &StorageError::FileNotFound) => CHECK_PART_FILE_NOT_FOUND,
            _ => CHECK_PART_UNKNOWN,
        }
    }
}

impl XlStorage {
// CheckParts check if path has necessary parts available.
    pub(crate) async fn check_parts(&self, _ctx: &Ctx, volume: &str, path: &str, file_info: FileInfo) -> Result<Box<CheckPartsResp>> {
        let volume_dir = self.get_vol_dir(volume)?;

        check_path_length(&path_join(&[&volume_dir, path]))?;

        // Already-persisted metadata can carry this even though the boundary now
        // refuses it, so the check belongs here too, not only at the wire edge.
        if file_info.has_negative_part_size() {
            return Err(StorageError::FileCorrupt.into());
        }

        let mut response = CheckPartsResp {
            // By default, all results have an unknown status
            results: vec![0; file_info.parts.len()],
        };

        for (i, part) in file_info.parts.iter().enumerate() {
            response.results[i] = self.check_part(&PartCheck {
                volume_dir: &volume_dir,
                path,
                data_dir: &file_info.data_dir,
                part_num: part.number as isize,
                expected_size: file_info.erasure.shard_file_size(part.size),
                skip_access_check: self.skip_access_checks(volume),
            });
        }

        Ok(Box::new(response))
    }

// deleteFile deletes a file or a directory if its empty unless recursive
    // is set to true. If the target is successfully deleted, it will recursively
    // move up the tree, deleting empty parent directories until it finds one
    // with files in it. Returns nil for a non-empty directory even when
    // recursive is set to false.
    pub(crate) async fn delete_file(&self, base_path: &str, delete_path: &str, recursive: bool, immediate: bool) -> Result<()> {
        if base_path == "" || delete_path == "" {
            return Ok(());
        }

        let bp = pathx::clean(base_path); // do not override basepath / or deletePath /
        let dp = pathx::clean(delete_path);
        if !dp.starts_with(&bp) || dp == bp {
            return Ok(());
        }

        let result = if recursive { self.move_to_trash(delete_path, true, immediate).await } else { remove_entries(&*self.host, delete_path) };
        if let Err(error) = result {
            return delete_file_error(error, delete_path);
        }

        // Delete parent directory obviously not recursively. Errors for
        // parent directories shouldn't trickle down. The trailing slash
        // removes only an empty directory: a concurrent writer can have
        // replaced the parent with a file, for example the xl.meta of an
        // object whose name is that parent path, and it must stay.
        let _ = Box::pin(self.delete_file(base_path, &(pathx::dir(&pathx::clean(delete_path)) + SLASH_SEPARATOR), false, false)).await;

        Ok(())
    }

// DeleteBulk - delete many files in bulk to trash.
    // this delete does not recursively delete empty
    // parents, if you need empty parent delete support
    // please use Delete() instead. This API is meant as
    // an optimization for Multipart operations.
    pub(crate) async fn delete_bulk(&self, _ctx: &Ctx, volume: &str, paths: Vec<String>) -> Result<()> {
        let volume_dir = self.get_vol_dir(volume)?;

        // Stat a volume entry.
        self.check_volume_access(volume, &volume_dir, StorageError::VolumeAccessDenied)?;

        for fp in paths.iter() {
            // Following code is needed so that we retain SlashSeparator suffix if any in
            // path argument.
            let file_path = path_join(&[&volume_dir, fp]);
            check_path_length(&file_path)?;

            self.move_to_trash(&file_path, false, false).await?;
        }

        Ok(())
    }

// Delete - delete a file at path.
    pub async fn delete(&self, _ctx: &Ctx, volume: &str, path: &str, delete_opts: DeleteOptions) -> Result<()> {
        let volume_dir = self.get_vol_dir(volume)?;

        // Stat a volume entry.
        self.check_volume_access(volume, &volume_dir, StorageError::VolumeAccessDenied)?;

        // Following code is needed so that we retain SlashSeparator suffix if any in
        // path argument.
        let file_path = path_join(&[&volume_dir, path]);
        check_path_length(&file_path)?;

        // Delete file and delete parent directory as well if it's empty.
        self.delete_file(&volume_dir, &file_path, delete_opts.recursive, delete_opts.immediate).await
    }
}

impl XlStorage {
/// Volumes below the system directory skip the access checks.
    pub fn skip_access_checks(&self, volume: &str) -> bool {
        self.sys.is_meta_bucket(volume)
    }
}
