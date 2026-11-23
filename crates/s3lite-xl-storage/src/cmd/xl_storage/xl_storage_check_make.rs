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
use crate::cmd::xl_storage::format_xl::is_valid_volname;
use crate::cmd::xl_storage::err_error::{list_vols, parse_format_file};
use crate::cmd::xl_storage::error_glob::map_os_error;
use crate::cmd::xl_storage::xl_storage::XlStorage;

impl XlStorage {
// The storage error of an error of reading format.json of the drive.
    pub(super) fn format_file_err(&self, err: Error) -> Error {
        // If the disk is still not initialized.
        let err = if os_is_not_exist(&err) {
            match check_access(&*self.host, &self.drive_path) {
                // Disk is present but missing `format.json`
                Ok(()) => return StorageError::UnformattedDisk.into(),
                Err(error) => error,
            }
        } else {
            err
        };
        if os_is_not_exist(&err) {
            return StorageError::DiskNotFound.into();
        }
        if os_is_permission(&err) {
            return StorageError::DiskAccessDenied.into();
        }
        storage_log_once_if(&GLOBAL_CONTEXT, Some(&err), "check-format-json", &[]); // log unexpected errors
        StorageError::CorruptedBackend.into()
    }

pub(crate) fn check_format_json(&self) -> Result<std::fs::Metadata> {
        lstat(&*self.host, &self.format_file).map_err(|error| self.format_file_err(error))
    }

// The drive found at (m, n) of the format must be at the place the endpoint says.
    pub(super) fn check_drive_ordering(&self, set_index: i32, n: i32) -> Result<()> {
        let ep = &self.endpoint;
        if (set_index as i64) == ep.set_idx && (n as i64) == ep.disk_idx {
            return Ok(());
        }
        let cached_disk_id = self.r_lock().disk_id.clone();
        storage_log_once_if(&GLOBAL_CONTEXT,
            Some(&anyhow!("unexpected drive ordering on pool: {}: found drive at (set={}, drive={}), expected at (set={}, drive={}): {}({}): {}",
                units::ordinal(ep.pool_idx + 1), units::ordinal(set_index + 1), units::ordinal(n + 1), units::ordinal(ep.set_idx + 1), units::ordinal(ep.disk_idx + 1),
                self.string(), cached_disk_id, StorageError::InconsistentDisk)), "drive-order-format-json", &[]);
        Err(StorageError::InconsistentDisk.into())
    }

// GetDiskID - returns the cached disk uuid
    pub fn get_disk_id(&self) -> Result<String> {
        let (disk_id, file_info) = {
            let guard = self.r_lock();
            // check if we have a valid disk ID that is less than 1 seconds old.
            if guard.format_file_info.is_some() && guard.disk_id != "" && guard.format_last_check.elapsed() <= Duration::from_secs(1) {
                return Ok(guard.disk_id.clone());
            }
            (guard.disk_id.clone(), guard.format_file_info.clone())
        };

        let fi = self.check_format_json()?;

        if file_info.as_ref().is_some_and(|f| xioutil::same_file(&fi, f)) && disk_id != "" {
            let mut guard = self.lock_exclusive();
            // If the file has not changed, just return the cached diskID information.
            guard.format_last_check = Timestamp::now();
            return Ok(disk_id);
        }

        let bytes = std::fs::read(&self.format_file).map_err(|error| self.format_file_err(error.into()))?;

        let format = parse_format_file(&bytes)?;

        let (set_index, n) = disk_format_index_of(&format, &format.erasure.this)?;

        let disk_id = format.erasure.this.clone();
        self.check_drive_ordering(set_index, n)?;
        {
            let mut sm = self.lock_exclusive();
            sm.disk_id = disk_id.clone();
            sm.format_legacy = format.legacy();
            sm.format_file_info = Some(Arc::new(fi));
            sm.format_data = bytes;
            sm.format_last_check = Timestamp::now();
        }
        Ok(disk_id)
    }

pub async fn make_vol_bulk(&self, ctx: &Ctx, volumes: Vec<String>) -> Result<()> {
        for volume in volumes.iter() {
            let result = self.make_vol(ctx, volume).await;
            if let Err(error) = &result
                && !s3lite_errkit::has(error, &StorageError::VolumeExists) {
                    return result;
                }
            disk_health_check_ok(ctx, result.as_ref().err());
        }
        Ok(())
    }

// Make a volume entry.
    pub async fn make_vol(&self, _ctx: &Ctx, volume: &str) -> Result<()> {
        if !is_valid_volname(volume) {
            return Err(RequestError::InvalidArgument.into());
        }

        let volume_dir = self.get_vol_dir(volume)?;

        if let Err(error) = check_access(&*self.host, &volume_dir) {
            // Volume does not exist we proceed to create.
            let res: Result<()> = if os_is_not_exist(&error) {
                // Make a volume entry, with mode 0777 mkdir honors system umask.
                make_all_directories(&*self.host, &volume_dir, FileMode(0o777), &self.drive_path)
            } else {
                Err(error)
            };
            return res.map_err(|error| map_os_error(error, StorageError::DiskAccessDenied));
        }

        // Stat succeeds we return StorageError::VolumeExists.
        Err(StorageError::VolumeExists.into())
    }

// ListVols - list volumes.
    pub async fn list_vols(&self, ctx: &Ctx) -> Result<Vec<VolInfo>> {
        list_vols(&*self.host, ctx, &self.drive_path)
    }
}
