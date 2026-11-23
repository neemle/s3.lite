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
use crate::cmd::xl_storage::err_error::almost_filled;
use crate::cmd::xl_storage::error_glob::{convert_access_error, map_os_error};
use crate::cmd::xl_storage::xl_storage::XlStorage;

impl XlStorage {
// StatVol - get volume info.
    pub async fn stat_vol(&self, _ctx: &Ctx, volume: &str) -> Result<VolInfo> {
        // Verify if volume is valid and it exists.
        let volume_dir = self.get_vol_dir(volume)?;

        // Stat a volume entry.
        let state = lstat(&*self.host, &volume_dir).map_err(|error| {
            if os_is_not_exist(&error) {
                StorageError::VolumeNotFound.into()
            } else {
                map_os_error(error, StorageError::DiskAccessDenied)
            }
        })?;
        // As os.Lstat() doesn't carry other than ModTime(), use ModTime()
        // as CreatedTime.
        let created_time = mod_time(&state);
        Ok(VolInfo {
            name: volume.to_string(),
            created: created_time, ..Default::default()
        })
    }

// DeleteVol - delete a volume.
    pub async fn delete_vol(&self, _ctx: &Ctx, volume: &str, force_delete: bool) -> Result<()> {
        // Verify if volume is valid and it exists.
        let volume_dir = self.get_vol_dir(volume)?;

        let result = if force_delete {
            self.move_to_trash(&volume_dir, true, true).await
        } else {
            remove_entries(&*self.host, &volume_dir)
        };

        result.map_err(|error| {
            if s3lite_errkit::has(&error, &StorageError::FileNotFound) || os_is_not_exist(&error) {
                StorageError::VolumeNotFound.into()
            } else if is_sys_err_not_empty(&error) {
                StorageError::VolumeNotEmpty.into()
            } else {
                map_os_error(error, StorageError::DiskAccessDenied)
            }
        })
    }

// ListDir - return all the entries at the given directory path.
    // If an entry is a directory it will be returned with a trailing SlashSeparator.
    pub async fn list_dir(&self, ctx: &Ctx, origvolume: &str, directory: &StoragePath, count: isize) -> Result<Vec<String>> {
        let StoragePath { volume, path: dir_path } = directory;
        if context_canceled(ctx) {
            return Err(anyhow::Error::from(ctx.err().unwrap_or(s3lite_ctx::CtxError::Canceled)).into());
        }

        self.check_orig_volume_access(origvolume)?;

        // Verify if volume is valid and it exists.
        let volume_dir = self.get_vol_dir(volume)?;

        let dir_path_abs = path_join(&[&volume_dir, dir_path]);
        let limit = usize::try_from(count).ok().filter(|limit| *limit > 0);
        let listing = list_entries(&*self.host, &dir_path_abs, limit);
        listing.map_err(|err| self.list_dir_err(volume, &volume_dir, err))
    }

// The original volume of a request, if there is one, must be accessible.
    pub(super) fn check_orig_volume_access(&self, origvolume: &str) -> Result<()> {
        if origvolume == "" || self.skip_access_checks(origvolume) {
            return Ok(());
        }
        let origvolume_dir = self.get_vol_dir(origvolume)?;
        check_access(&*self.host, &origvolume_dir).map_err(|error| convert_access_error(error, StorageError::VolumeAccessDenied))
    }

// The error of ListDir for an error of reading the directory: a missing directory in a missing volume is told by
    // the access error of the volume.
    pub(super) fn list_dir_err(&self, volume: &str, volume_dir: &str, err: Error) -> Error {
        if s3lite_errkit::has(&err, &StorageError::FileNotFound) && !self.skip_access_checks(volume)
            && let Err(ierr) = check_access(&*self.host, volume_dir) {
                return convert_access_error(ierr, StorageError::VolumeAccessDenied);
            }
        err
    }

// Reads xl.meta of an object for deleteVersions; `true` when it is the legacy xl.json of an older drive format
    // (which is looked at only when the drive has the legacy format).
    pub(super) fn read_meta_for_delete_versions(
        &self, ctx: &Ctx, volume: &str, volume_dir: &str, path: &str,
    ) -> Result<(Vec<u8>, bool)> {
        let legacy = self.r_lock().format_legacy;
        match self.read_all_data_with_dm_time(ctx, volume, volume_dir, &path_join(&[volume_dir, path, XL_STORAGE_FORMAT_FILE])) {
            Ok((buffer, _)) => Ok((buffer, false)),
            Err(error) if !s3lite_errkit::has(&error, &StorageError::FileNotFound) => Err(error),
            Err(_) if legacy => {
                let v1_path = path_join(&[volume_dir, path, XL_STORAGE_FORMAT_FILE_V1]);
                let (buffer, _) = self.read_all_data_with_dm_time(ctx, volume, volume_dir, &v1_path)?;
                Ok((buffer, true))
            }
            Err(_) if self.skip_access_checks(volume) => Ok((Vec::new(), false)),
            // (a missing volume is told by the read itself)
            Err(_) => Err(StorageError::FileNotFound.into()),
        }
    }

// Removes the version of fi from xlMeta; the data directory of the version, if it has one. A version that does not
    // exist is ignored (None).
    pub(super) fn remove_version_from_meta(xl_meta: &mut XlMetaV2, file_info: &FileInfo) -> Result<Option<String>> {
        match xl_meta.delete_version(file_info.clone()) {
            Ok(data_dir) => Ok(Some(data_dir)),
            Err(error) => {
                let missing = s3lite_errkit::has(&error, &StorageError::FileNotFound)
                    || s3lite_errkit::has(&error, &StorageError::FileVersionNotFound);
                // Ignore these since they do not exist
                if !file_info.deleted && missing { Ok(None) } else { Err(error) }
            }
        }
    }

// Drops the inline data of a version that was removed from xlMeta.
    pub(super) fn drop_inline_data(xl_meta: &mut XlMetaV2, file_info: &FileInfo, data_dir: &str) {
        let mut version_id = file_info.version_id.clone();
        if version_id == "" {
            version_id = NULL_VERSION_ID.to_string();
        }

        // PR #11758 used DataDir, preserve it
        // for users who might have used master
        // branch
        xl_meta.data.remove(&[&version_id, data_dir]);
    }

// Deletes the data directory of a version that was removed from xlMeta.
    pub(super) async fn trash_version_data_dir(&self, file_path: &str) -> Result<()> {
        // We need to attempt delete "dataDir" on the disk
        // due to a CopyObject() bug where it might have
        // inlined the data incorrectly, to avoid a situation
        // where we potentially leave "DataDir"
        check_path_length(file_path)?;
        match self.move_to_trash(file_path, true, false).await {
            Err(error) if !s3lite_errkit::has(&error, &StorageError::FileNotFound) => Err(error),
            _ => Ok(()),
        }
    }

pub(crate) async fn delete_file_versions(&self, ctx: &Ctx, volume: &str, path: &str, fis: &[FileInfo]) -> Result<()> {
        let volume_dir = self.get_vol_dir(volume)?;

        let (buffer, legacy_json) = self.read_meta_for_delete_versions(ctx, volume, &volume_dir, path)?;

        if legacy_json {
            // Delete the meta file, if there are no more versions the
            // top level parent is automatically removed.
            return self.delete_file(&volume_dir, &path_join(&[&volume_dir, path]), true, false).await;
        }

        let mut xl_meta = XlMetaV2::with_settings(self.host.xl_meta_settings());
        xl_meta.load_or_convert(&buffer)?;

        for file_info in fis.iter() {
            let Some(data_dir) = Self::remove_version_from_meta(&mut xl_meta, file_info)? else {
                continue;
            };
            if data_dir != "" {
                Self::drop_inline_data(&mut xl_meta, file_info, &data_dir);
                self.trash_version_data_dir(&path_join(&[&volume_dir, path, &data_dir])).await?;
            }
        }

        let last_version = xl_meta.versions.is_empty();
        if !last_version {
            let wbuf = xl_meta.append_to(meta_data_pool_get())?;
            // defer metaDataPoolPut(buf)
            let result = self.write_all(ctx, volume, &path_join(&[path, XL_STORAGE_FORMAT_FILE]), wbuf.clone()).await;
            meta_data_pool_put(wbuf);
            return result;
        }

        self.delete_file(&volume_dir, &path_join(&[&volume_dir, path, XL_STORAGE_FORMAT_FILE]), true, false).await
    }

// DeleteVersions deletes slice of versions, it can be same object
    // or multiple objects.
    pub async fn delete_versions(&self, ctx: &Ctx, volume: &str, versions: Vec<FileInfoVersions>, _opts: DeleteOptions) -> Vec<Option<Error>> {
        let mut errs: Vec<Option<Error>> = Vec::with_capacity(versions.len());
        for _ in 0..versions.len() {
            errs.push(None);
        }

        for (i, fiv) in versions.iter().enumerate() {
            if context_canceled(ctx) {
                errs[i] = Some(anyhow::Error::from(ctx.err().unwrap_or(s3lite_ctx::CtxError::Canceled)).into());
                continue;
            }
            errs[i] = self.delete_file_versions(ctx, volume, &fiv.name, &fiv.versions).await.err();
            disk_health_check_ok(ctx, errs[i].as_ref());
        }

        errs
    }

pub(crate) async fn cleanup_trash_immediate_callers(&self, ctx: &Ctx) {
        let Some(mut receiver) = self.immediate_purge_rx.lock().take() else { return };
        loop {
            tokio::select! {
                _ = ctx.cancelled() => {
                    return;
                }
                entry = receiver.recv() => {
                    let Some(entry) = entry else { return };
                    // Add deadlines such that immediate purge is not
                    // perpetually hung here.
                    let w = xioutil::new_deadline_worker(self.host.drive_max_timeout());
                    let host = self.host.clone();
                    let _ = w.run(move || {
                        remove_directory_tree(&*host, &entry)
                    }).await;
                }
            }
        }
    }

pub(crate) fn disk_almost_filled(&self) -> bool {
        self.disk_info_cache.get_value().is_ok_and(|info| almost_filled(&info))
    }
}
