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
use crate::cmd::xl_storage::constants::XL_STORAGE_FORMAT_FILE_BACKUP;
use crate::cmd::xl_storage::err_error::ctx_canceled_err;
use crate::cmd::xl_storage::xl_storage::XlStorage;
use crate::cmd::xl_storage::write_spec::WriteSpec;
use crate::cmd::xl_storage::rename_state::RenameState;

impl XlStorage {
/// commitRename writes the new xl.meta next to the source, moves the data dir and commits the meta file.
    pub(super) async fn commit_rename(&self, ctx: &Ctx, state: &RenameState<'_>, new_dst_buf: &[u8]) -> Result<()> {
        if context_canceled(ctx) {
            return Err(ctx_canceled_err(ctx));
        }

        self.stage_new_meta(ctx, state, new_dst_buf).await?;

        if state.data_not_inline {
            self.rename_data_dir(ctx, state).await?;
        }

        // If we have oldDataDir then we must preserve current xl.meta
        // as backup, in-case needing renames().
        if state.old_data_dir != "" {
            self.backup_old_meta(ctx, state).await?;
        }

        // Commit meta-file
        self.commit_meta_file(state).await?;

        if state.mv.src.volume != self.sys.multipart() {
            // srcFilePath is some-times the tmp volume, an attempt to
            // remove the temporary folder is enough since at this point
            // ideally all transaction should be complete.
            let _ = remove_entries(&*self.host, &pathx::dir(&state.src_file_path));
        } else {
            let _ = self.delete_file(&state.src_volume_dir, &pathx::dir(&state.src_file_path), true, false).await;
        }
        Ok(())
    }

/// stageNewMeta writes the new xl.meta into the source volume.
    pub(super) async fn stage_new_meta(&self, ctx: &Ctx, state: &RenameState<'_>, new_dst_buf: &[u8]) -> Result<()> {
        let meta_path = path_join(&[&state.mv.src.path, XL_STORAGE_FORMAT_FILE]);
        if let Err(error) = self.write_all(ctx, &state.mv.src.volume, &meta_path, new_dst_buf.to_vec()).await {
            self.rollback_legacy(state).await;
            return Err(os_err_to_file_err(Some(error)).unwrap());
        }
        disk_health_check_ok(ctx, None);
        Ok(())
    }

/// renameDataDir moves the data dir of an object that has its xl.meta not saved inline.
    pub(super) async fn rename_data_dir(&self, ctx: &Ctx, state: &RenameState<'_>) -> Result<()> {
        if state.healing {
            // renameAll only for objects that have xl.meta not saved inline.
            // this must be done in healing only, otherwise it is expected
            // that for fresh PutObject() call dstDataPath can never exist.
            // if its an overwrite then the caller deletes the DataDir
            // in a separate RPC call.
            let _ = self.move_to_trash(&state.dst_data_path, true, false).await;

            // If we are healing we should purge any legacyDataPath content,
            // that was previously preserved during PutObject() call
            // on a versioned bucket.
            let _ = self.move_to_trash(&state.legacy_data_path, true, false).await;
        }
        if let Err(error) = rename_all(&*self.host, &state.src_data_path, &state.dst_data_path, &state.skip_parent) {
            // renameAll() creates the object directory before the rename; if the
            // staged data was already gone, drop it and its parents while empty,
            // otherwise they outlive the other objects there and are listed as an
            // empty prefix. The trailing slash removes only an empty directory.
            self.cleanup_failed_rename(state).await;
            return Err(os_err_to_file_err(Some(error)).unwrap());
        }
        disk_health_check_ok(ctx, None);
        Ok(())
    }

/// backupOldMeta preserves the current xl.meta inside the oldDataDir.
    pub(super) async fn backup_old_meta(&self, ctx: &Ctx, state: &RenameState<'_>) -> Result<()> {
        let backup_path = path_join(&[&state.mv.dst.path, &state.old_data_dir, XL_STORAGE_FORMAT_FILE_BACKUP]);
        let w = WriteSpec { data: &state.dst_buf, sync: true, skip_parent: &state.skip_parent };
        if let Err(error) = self.write_whole_file(ctx, &state.mv.dst.volume, &backup_path, w).await {
            self.rollback_legacy(state).await;
            return Err(os_err_to_file_err(Some(error)).unwrap());
        }
        disk_health_check_ok(ctx, None);
        Ok(())
    }

/// commitMetaFile renames the staged xl.meta over the destination's.
    pub(super) async fn commit_meta_file(&self, state: &RenameState<'_>) -> Result<()> {
        let Err(error) = rename_all(&*self.host, &state.src_file_path, &state.dst_file_path, &state.skip_parent) else {
            return Ok(());
        };
        // As with the data rename, renameAll() may have created the
        // object directory; drop it and its parents while empty. A moved
        // data directory keeps it, since the trailing slash removes only an
        // empty directory.
        self.cleanup_failed_rename(state).await;
        let error = os_err_to_file_err(Some(error)).unwrap();
        if s3lite_errkit::has(&error, &StorageError::FileNotFound) {
            // The staged xl.meta disappeared between staging and commit.
            // This is a write-quorum failure, not a missing object; use a
            // dedicated error so the object layer returns 503 instead of
            // mapping it to ObjectNotFound (404).
            return Err(StorageError::CommitMetaMissing.into());
        }
        Err(error)
    }

/// cleanupFailedRename un-rolls the preserved legacy data and drops what a failed renameAll() left behind.
    pub(super) async fn cleanup_failed_rename(&self, state: &RenameState<'_>) {
        // Any failed rename calls un-roll previous transaction.
        self.rollback_legacy(state).await;
        // if its a partial rename() do not attempt to delete recursively.
        let _ = self.delete_file(&state.dst_volume_dir, &state.dst_data_path, false, false).await;
        let _ = self.delete_file(&state.dst_volume_dir, &(pathx::dir(&state.dst_file_path) + SLASH_SEPARATOR), false, false).await;
    }

/// logRenameDataError logs a failed RenameData once, unless the failure is an expected one.
    pub(super) fn log_rename_data_error(&self, ctx: &Ctx, mv: &RenameMove, err: &Error) {
        let ignored_errs = [
            StorageError::FileNotFound,
            StorageError::VolumeNotFound,
            StorageError::FileVersionNotFound,
            StorageError::DiskNotFound,
            StorageError::UnformattedDisk,
            StorageError::MaxVersionsExceeded,
            StorageError::FileAccessDenied,
        ];
        if ignored_errs.iter().any(|ignored| s3lite_errkit::has(err, ignored)) || context_canceled(ctx) {
            return;
        }
        // Only log these errors if context is not yet canceled.
        storage_log_once_if(ctx, Some(&anyhow!("drive:{}, srcVolume: {}, srcPath: {}, dstVolume: {}:, dstPath: {} - error {}",
            self.drive_path,
            mv.src.volume, mv.src.path,
            mv.dst.volume, mv.dst.path,
            err)), &("xl-storage-rename-data-".to_string() + &mv.dst.volume), &[]);
    }
}
