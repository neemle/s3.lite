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
use crate::cmd::xl_storage::xl_storage::XlStorage;
use crate::cmd::xl_storage::send_ptr::SendPtr;

impl XlStorage {
pub(crate) fn move_to_trash_no_deadline(&self, file_path: &str, recursive: bool, immediate_purge: bool) -> Result<()> {
        let path_uuid = must_get_uuid();
        let target_path = pathx::join(&[self.drive_path.as_str(), self.sys.trash(), &path_uuid]);
        let meta_dir = pathx::join(&[self.drive_path.as_str(), self.sys.meta()]);

        let error: Result<()>;
        if recursive {
            error = rename_all(&*self.host, file_path, &target_path, &meta_dir);
        } else {
            error = rename(&*self.host, file_path, &target_path);
        }

        let mut target_path2 = String::new();
        if immediate_purge && has_suffix(file_path, SLASH_SEPARATOR) {
            // With immediate purge also attempt deleting for `__XL_DIR__` folder/directory objects.
            target_path2 = pathx::join(&[self.drive_path.as_str(), self.sys.trash(), &must_get_uuid()]);
            let _ = rename_all(&*self.host, &encode_dir_object(file_path), &target_path2, &meta_dir);
        }

        // ENOSPC is a valid error from rename(); remove instead of rename in that case
        if let Err(err) = &error
            && (s3lite_errkit::has(err, &StorageError::DiskFull) || is_sys_err_no_space(err)) {
                // Avoid the immediate purge since not needed
                return if recursive { remove_directory_tree(&*self.host, file_path) } else { remove_entries(&*self.host, file_path) };
            }

        error?;

        // immediately purge the target
        if immediate_purge || self.disk_almost_filled() {
            self.purge_trash_targets([target_path, target_path2]);
        }
        Ok(())
    }

// Hands the targets that were moved to the trash over to the immediate purge.
    pub(super) fn purge_trash_targets(&self, targets: [String; 2]) {
        for target in targets {
            if target == "" {
                continue;
            }
            if self.immediate_purge.try_send(target.clone()).is_err() {
                // Too much back pressure, we will perform the delete
                // blocking at this point we need to serialize operations.
                let _ = remove_directory_tree(&*self.host, &target);
            }
        }
    }

pub(crate) async fn read_all_data(&self, ctx: &Ctx, volume: &str, volume_dir: &str, file_path: &str) -> Result<Vec<u8>> {
        let (data, _) = self.read_all_data_with_dm_time(ctx, volume, volume_dir, file_path)?;
        Ok(data)
    }

pub(crate) async fn move_to_trash(&self, file_path: &str, recursive: bool, immediate_purge: bool) -> Result<()> {
        let w = xioutil::new_deadline_worker(self.host.drive_max_timeout());
        // TODO(port): DeadlineWorker.Run needs a 'static closure; s/filePath are passed by raw pointer (they outlive the awaited call).
        let sp = SendPtr(self as *const XlStorage);
        let file_path = file_path.to_string();
        w.run(move || -> Result<()> {
            let storage = sp.get();
            storage.move_to_trash_no_deadline(&file_path, recursive, immediate_purge)
        }).await
    }
}
