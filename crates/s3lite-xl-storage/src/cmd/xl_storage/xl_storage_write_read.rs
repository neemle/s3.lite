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
use crate::cmd::xl_storage::format_xl::check_path_length;
use crate::cmd::xl_storage::err_error::{rename_legacy_err, version_not_found_err};
use crate::cmd::xl_storage::error_glob::convert_access_error;
use crate::cmd::xl_storage::xl_storage::XlStorage;
use crate::cmd::xl_storage::delete_version_req::DeleteVersionReq;
use crate::cmd::xl_storage::volume_path::VolumePath;
use crate::cmd::xl_storage::meta_target::MetaTarget;
use crate::cmd::xl_storage::volume_file::VolumeFile;
use crate::cmd::xl_storage::write_spec::WriteSpec;

impl XlStorage {
// The xl.meta bytes (not empty) of the object of DeleteVersion and whether they are the legacy xl.json of an older
    // drive format; None when there is none and a delete marker has to be created instead.
    pub(super) async fn read_meta_for_delete_version(
        &self, ctx: &Ctx, request: &DeleteVersionReq<'_>, volume_dir: &str,
    ) -> Result<Option<(Vec<u8>, bool)>> {
        let file_info = &request.fi;
        let file_path = path_join(&[volume_dir, request.path]);
        let error = match self.read_all_data(ctx, request.volume, volume_dir, &path_join(&[&file_path, XL_STORAGE_FORMAT_FILE])).await {
            Ok(bytes) if bytes.is_empty() => return Err(version_not_found_err(file_info)),
            Ok(bytes) => return Ok(Some((bytes, false))),
            Err(error) => error,
        };
        if !s3lite_errkit::has(&error, &StorageError::FileNotFound) {
            return Err(error);
        }
        if file_info.deleted && request.force_del_marker {
            return Ok(None);
        }

        let legacy = self.r_lock().format_legacy;
        if !legacy {
            return Err(version_not_found_err(file_info));
        }
        match self.read_all(ctx, request.volume, &path_join(&[request.path, XL_STORAGE_FORMAT_FILE_V1])).await {
            Ok(bytes) if bytes.is_empty() => Err(version_not_found_err(file_info)),
            Ok(bytes) => Ok(Some((bytes, true))),
            Err(error) if s3lite_errkit::has(&error, &StorageError::FileNotFound) && file_info.version_id != "" => {
                Err(StorageError::FileVersionNotFound.into())
            }
            Err(error) => Err(error),
        }
    }

// DeleteVersion - deletes FileInfo metadata for path at `xl.meta`. forceDelMarker
    // will force creating a new `xl.meta` to create a new delete marker
    pub(crate) async fn delete_version(&self, ctx: &Ctx, request: DeleteVersionReq<'_>) -> Result<()> {
        let (volume, path) = (request.volume, request.path);
        if has_suffix(path, SLASH_SEPARATOR) {
            // Not recursive and not immediate.
            return self.delete(ctx, volume, path, DeleteOptions::default()).await;
        }

        let volume_dir = self.get_vol_dir(volume)?;

        // Validate file path length, before reading.
        let file_path = path_join(&[&volume_dir, path]);
        check_path_length(&file_path)?;

        let Some((buffer, legacy_json)) = self.read_meta_for_delete_version(ctx, &request, &volume_dir).await? else {
            // Create a new xl.meta with a delete marker in it
            return self.write_metadata(ctx, MetaTarget { origvolume: "", volume, path }, request.fi).await;
        };

        if legacy_json {
            if request.fi.expire_restored {
                return Ok(()); // Legacy objects cannot contain a completed transition.
            }
            // Delete the meta file, if there are no more versions the
            // top level parent is automatically removed.
            return self.delete_file(&volume_dir, &path_join(&[&volume_dir, path]), true, false).await;
        }

        let mut xl_meta = XlMetaV2::with_settings(self.host.xl_meta_settings());
        xl_meta.load_or_convert(&buffer)?;

        let data_dir = xl_meta.delete_version(request.fi.clone())?;
        if data_dir != "" {
            Self::drop_inline_data(&mut xl_meta, &request.fi, &data_dir);
            self.trash_version_data_dir(&path_join(&[&volume_dir, path, &data_dir])).await?;
        }

        self.store_meta_after_delete_version(ctx, &request, &volume_dir, &xl_meta).await
    }

// Stores the xl.meta of DeleteVersion after the version was removed from it: it stays for the other versions, an
    // object without versions is removed (the backup xl.meta comes back for an undone write).
    pub(super) async fn store_meta_after_delete_version(
        &self, ctx: &Ctx, request: &DeleteVersionReq<'_>, volume_dir: &str, xl_meta: &XlMetaV2,
    ) -> Result<()> {
        let (volume, path) = (request.volume, request.path);
        if !xl_meta.versions.is_empty() {
            // xl.meta must still exist for other versions, dataDir is purged.
            let wbuf = xl_meta.append_to(meta_data_pool_get())?;
            // defer metaDataPoolPut(buf)
            let result = self.write_all_meta(ctx, volume, &path_join(&[path, XL_STORAGE_FORMAT_FILE]), WriteSpec { data: &wbuf, sync: true, skip_parent: "" }).await;
            meta_data_pool_put(wbuf);
            return result;
        }

        let options = &request.opts;
        if options.undo_write && options.old_data_dir != "" {
            let file_path = path_join(&[volume_dir, path]);
            return rename_all(&*self.host, &path_join(&[&file_path, &options.old_data_dir, XL_STORAGE_FORMAT_FILE_BACKUP]), &path_join(&[&file_path, XL_STORAGE_FORMAT_FILE]), &file_path);
        }

        self.delete_file(volume_dir, &path_join(&[volume_dir, path, XL_STORAGE_FORMAT_FILE]), true, false).await
    }

// Updates only metadata for a given version.
    pub(crate) async fn update_metadata(
        &self, ctx: &Ctx, at: VolumePath<'_>, file_info: FileInfo, options: UpdateMetadataOpts,
    ) -> Result<()> {
        let VolumePath { volume, path } = at;
        if file_info.metadata.is_empty() {
            return Err(RequestError::InvalidArgument.into());
        }

        let volume_dir = self.get_vol_dir(volume)?;

        // Validate file path length, before reading.
        let file_path = path_join(&[&volume_dir, path]);
        check_path_length(&file_path)?;

        let buffer = match self.read_all(ctx, volume, &path_join(&[path, XL_STORAGE_FORMAT_FILE])).await {
            Ok(bytes) => bytes,
            Err(error) => {
                if s3lite_errkit::has(&error, &StorageError::FileNotFound) && file_info.version_id != "" {
                    return Err(StorageError::FileVersionNotFound.into());
                }
                return Err(error);
            }
        };
        // defer metaDataPoolPut(buf)

        if !is_xl2_v1_format(&buffer) {
            return Err(StorageError::FileVersionNotFound.into());
        }

        let mut xl_meta = XlMetaV2::with_settings(self.host.xl_meta_settings());
        xl_meta.load(&buffer)?;

        xl_meta.update_object_version(file_info)?;

        let wbuf = xl_meta.append_to(meta_data_pool_get())?;
        // defer metaDataPoolPut(wbuf)

        let result = self.write_all_meta(ctx, volume, &path_join(&[path, XL_STORAGE_FORMAT_FILE]), WriteSpec { data: &wbuf, sync: !options.no_persistence, skip_parent: "" }).await;
        meta_data_pool_put(wbuf);
        meta_data_pool_put(buffer);
        result
    }

// Writes the first xl.meta of an object that has only the version `fi`.
    pub(super) async fn write_fresh_metadata(&self, ctx: &Ctx, target: MetaTarget<'_>, file_info: FileInfo) -> Result<()> {
        let MetaTarget { origvolume, volume, path } = target;
        if origvolume != "" {
            let origvolume_dir = self.get_vol_dir(origvolume)?;

            if !self.skip_access_checks(origvolume) {
                // Stat a volume entry.
                check_access(&*self.host, &origvolume_dir)
                    .map_err(|error| convert_access_error(error, StorageError::VolumeAccessDenied))?;
            }
        }

        let mut xl_meta = XlMetaV2::with_settings(self.host.xl_meta_settings());
        xl_meta.add_version(file_info)?;
        let buffer = xl_meta.append_to(meta_data_pool_get())?;
        // defer metaDataPoolPut(buf)
        // First writes for special situations do not write to stable storage.
        // this is currently used by
        // - emphemeral objects such as objects created during listObjects() calls
        let ok = volume == self.sys.multipart(); // - newMultipartUpload() call must be synced to drives.
        let result = self.write_whole_file(ctx, volume, &path_join(&[path, XL_STORAGE_FORMAT_FILE]), WriteSpec { data: &buffer, sync: ok, skip_parent: "" }).await;
        meta_data_pool_put(buffer);
        result
    }

// Adds the version `fi` to the xl.meta in `buf` (a missing, legacy or corrupted one starts a new xl.meta) and
    // returns the new xl.meta bytes.
    pub(super) fn add_version_to_meta_buf(&self, buffer: Vec<u8>, file_info: FileInfo) -> Result<Vec<u8>> {
        let mut xl_meta = XlMetaV2::with_settings(self.host.xl_meta_settings());
        // A legacy one is both legacy and without proper version.
        if is_xl2_v1_format(&buffer) && xl_meta.load(&buffer).is_err() {
            // Corrupted data, reset and write.
            xl_meta = XlMetaV2::with_settings(self.host.xl_meta_settings());
        }

        xl_meta.add_version(file_info)?;

        meta_data_pool_put(buffer);
        xl_meta.append_to(meta_data_pool_get())
        // defer metaDataPoolPut(buf)
    }

// WriteMetadata - writes FileInfo metadata for path at `xl.meta`
    pub(crate) async fn write_metadata(&self, ctx: &Ctx, target: MetaTarget<'_>, file_info: FileInfo) -> Result<()> {
        if file_info.fresh {
            return self.write_fresh_metadata(ctx, target, file_info).await;
        }
        let MetaTarget { volume, path, .. } = target;

        let buffer: Vec<u8> = match self.read_all(ctx, volume, &path_join(&[path, XL_STORAGE_FORMAT_FILE])).await {
            Ok(bytes) => bytes,
            Err(error) if s3lite_errkit::has(&error, &StorageError::FileNotFound) => Vec::new(),
            Err(error) => return Err(error),
        };
        // defer metaDataPoolPut(buf)

        let buffer = self.add_version_to_meta_buf(buffer, file_info)?;

        let result = self.write_all(ctx, volume, &path_join(&[path, XL_STORAGE_FORMAT_FILE]), buffer.clone()).await;
        meta_data_pool_put(buffer);
        result
    }

/// Renames the xl.json of an object of a legacy drive to its xl.meta (the callers make sure that the drive has the
    /// legacy format).
    pub(crate) fn rename_legacy_metadata(&self, volume_dir: &str, path: &str) -> Result<()> {
        // Validate file path length, before reading.
        let file_path = path_join(&[volume_dir, path]);
        check_path_length(&file_path)?;

        let src_file_path = path_join(&[&file_path, XL_STORAGE_FORMAT_FILE_V1]);
        let dst_file_path = path_join(&[&file_path, XL_STORAGE_FORMAT_FILE]);

        // Renaming xl.json to xl.meta should be fully synced to disk.
        let error = rename(&*self.host, &src_file_path, &dst_file_path)
            .map_err(|error| rename_legacy_err(error, &src_file_path, &dst_file_path));
        // defer func() { if err == nil && s.globalSync { globalSync() } }()
        if error.is_ok() && self.global_sync {
            // Sync to disk only upon success.
            global_sync(&*self.host);
        }
        error
    }

// The error of readRaw for an error of reading xl.meta without its data: a missing xl.meta in a missing volume is
    // told by the access error of the volume.
    pub(super) fn raw_metadata_err(&self, file: &VolumeFile<'_>, err: Error) -> Error {
        if os_is_not_exist(&err)
            && !self.skip_access_checks(file.volume)
            && let Err(aerr) = check_access(&*self.host, file.volume_dir)
            && os_is_not_exist(&aerr) {
                return StorageError::VolumeNotFound.into();
            }
        os_err_to_file_err(err).unwrap()
    }
}
