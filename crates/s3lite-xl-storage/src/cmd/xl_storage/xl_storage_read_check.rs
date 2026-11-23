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
use crate::cmd::xl_storage::err_error::{common_open_error, direct_open_error, read_file_open_error, read_verified};
use crate::cmd::xl_storage::error_glob::convert_access_error;
use crate::cmd::xl_storage::xl_storage::XlStorage;
use crate::cmd::xl_storage::volume_file::VolumeFile;

impl XlStorage {
// ReadVersion - reads metadata and returns FileInfo at path `xl.meta`
    // for all objects less than `32KiB` this call returns data as well
    // along with metadata.
    pub(crate) async fn read_version(&self, ctx: &Ctx, loc: &VersionLoc, options: ReadOptions) -> Result<FileInfo> {
        let (volume, path, version_id) = (loc.path.volume.as_str(), loc.path.path.as_str(), loc.version_id.as_str());
        self.check_orig_volume(&loc.origvolume)?;

        let volume_dir = self.get_vol_dir(volume)?;

        // Validate file path length, before reading.
        let file_path = path_join(&[&volume_dir, path]);
        check_path_length(&file_path)?;

        let read_data = options.read_data;

        let buffer = match self.read_raw(ctx, &VolumeFile { volume, volume_dir: &volume_dir, file_path: &file_path }, read_data) {
            Ok((bytes, _)) => bytes,
            Err(error) if s3lite_errkit::has(&error, &StorageError::FileNotFound) && version_id != "" => {
                return Err(StorageError::FileVersionNotFound.into());
            }
            Err(error) => return Err(error),
        };

        let mut file_info = get_file_info(&buffer, volume, path, version_id, FileInfoOpts {
            data: options.read_data,
            incl_free_versions: options.incl_free_versions,
            ..Default::default()
        })?;

        if file_info.data.as_ref().map_or(0, std::vec::Vec::len) == 0 {
            // We did not read inline data, so we have no references.
            meta_data_pool_put(buffer); // defer
        }

        // Delete markers have no payload. In particular, do not manufacture an
        // inline-data metadata key when healing their zero-size FileInfo.
        if read_data && !file_info.deleted && !self.inline_data_settled(&mut file_info, &volume_dir, path)
            && let Some(data_path) = self.small_part_path(&file_info, &volume_dir, path) {
                file_info.data = Some(self.read_all_data(ctx, volume, &volume_dir, &data_path).await?);
            }

        Ok(file_info)
    }

/// checkOrigVolume verifies the optional original volume of a request exists (empty means none was given).
    pub(crate) fn check_orig_volume(&self, origvolume: &str) -> Result<()> {
        if origvolume == "" {
            return Ok(());
        }
        let origvolume_dir = self.get_vol_dir(origvolume)?;
        self.check_volume_access(origvolume, &origvolume_dir, StorageError::VolumeAccessDenied)
    }

/// checkVolumeAccess stats a volume entry unless the volume skips access checks; an access error maps through
    /// convertAccessError with permErr as the permission-denied error.
    pub(crate) fn check_volume_access(&self, volume: &str, volume_dir: &str, perm_err: StorageError) -> Result<()> {
        if self.skip_access_checks(volume) {
            return Ok(());
        }
        check_access(&*self.host, volume_dir).map_err(|error| convert_access_error(error, perm_err))
    }

/// inlineDataSettled decides the inline-data state of an already read version; true means `fi` is final.
    pub(super) fn inline_data_settled(&self, file_info: &mut FileInfo, volume_dir: &str, path: &str) -> bool {
        if file_info.data.as_ref().map_or(0, std::vec::Vec::len) == 0 && file_info.size != 0 {
            return false;
        }
        if file_info.inline_data() {
            // If written with header we are fine.
            return true;
        }
        if file_info.size == 0 || (file_info.version_id == "" || file_info.version_id == NULL_VERSION_ID) {
            // If versioned we have no conflicts.
            file_info.set_inline_data();
            return true;
        }

        // For overwritten objects without header we might have a
        // conflict with data written later. Check the data path
        // if there is a part with data.
        let part_path = format!("part.{}", file_info.parts[0].number);
        let data_path = path_join(&[path, &file_info.data_dir, &part_path]);
        if lstat(&*self.host, &path_join(&[volume_dir, &data_path])).is_err() {
            // Set the inline header, our inlined data is fine.
            file_info.set_inline_data();
            return true;
        }
        // Data exists on disk, remove the version from metadata.
        file_info.data = None;
        false
    }

/// smallPartPath is the path of the only part of a small, not yet transitioned object whose data is read along.
    pub(super) fn small_part_path(&self, file_info: &FileInfo, volume_dir: &str, path: &str) -> Option<String> {
        // Reading data for small objects when
        // - object has not yet transitioned
        // - object has maximum of 1 parts
        if !(file_info.transition_status == "" && file_info.data_dir != "" && file_info.parts.len() == 1) {
            return None;
        }
        let mut inline_block = self.host.inline_block();
        if inline_block <= 0 {
            inline_block = 128 * units::KIB;
        }
        if file_info.erasure.shard_file_size(file_info.parts[0].actual_size) > inline_block {
            return None;
        }
        Some(path_join(&[volume_dir, path, &file_info.data_dir, &format!("part.{}", file_info.parts[0].number)]))
    }

pub(crate) fn read_all_data_with_dm_time(&self, ctx: &Ctx, volume: &str, volume_dir: &str, file_path: &str) -> Result<(Vec<u8>, Timestamp)> {
        if context_canceled(ctx) {
            return Err(anyhow::Error::from(ctx.err().unwrap_or(s3lite_ctx::CtxError::Canceled)).into());
        }

        let mut f = open_file(&*self.host, file_path, READ_MODE, FileMode(0o666))
            .map_err(|err| self.read_open_error(err, volume, volume_dir))?;
        // defer f.Close() -- closed on drop

        // Get size for precise allocation.
        let stat = f.metadata()?;
        if stat.is_dir() {
            return Err(StorageError::FileNotFound.into());
        }

        // Read into appropriate buffer.
        let size = stat.len() as i64;
        let mut buffer: Vec<u8>;
        if size <= META_DATA_READ_DEFAULT as i64 {
            buffer = meta_data_pool_get();
            buffer.resize(size as usize, 0);
        } else {
            buffer = vec![0u8; size as usize];
        }

        // Read file...
        let result = std::io::Read::read_exact(&mut f, &mut buffer);

        if let Some(error) = os_err_to_file_err(result.err().map(Error::from)) {
            return Err(error);
        }
        Ok((buffer, mod_time(&stat)))
    }

/// readOpenError maps the error of opening a file for readAllDataWithDMTime to the storage error callers expect.
    pub(super) fn read_open_error(&self, err: Error, volume: &str, volume_dir: &str) -> Error {
        if os_is_not_exist(&err) {
            // Check if the object doesn't exist because its bucket
            // is missing in order to return the correct error.
            return self.not_found_or_volume_missing(volume, volume_dir);
        }
        if is_sys_err_not_dir(&err) {
            return StorageError::FileNotFound.into();
        }
        common_open_error(err)
    }

/// notFoundOrVolumeMissing is the error for a file missing below `volumeDir`: VolumeNotFound when the volume itself
    /// is gone, FileNotFound otherwise.
    pub(crate) fn not_found_or_volume_missing(&self, volume: &str, volume_dir: &str) -> Error {
        if !self.skip_access_checks(volume) && check_access(&*self.host, volume_dir).is_err_and(|err| os_is_not_exist(&err)) {
            return StorageError::VolumeNotFound.into();
        }
        StorageError::FileNotFound.into()
    }

// ReadAll is a raw call, reads content at any path and returns the buffer.
    pub async fn read_all(&self, ctx: &Ctx, volume: &str, path: &str) -> Result<Vec<u8>> {
        // Specific optimization to avoid re-read from the drives for `format.json`
        // in-case the caller is a network operation.
        if volume == self.sys.meta() && path == FORMAT_CONFIG_FILE {
            let format_data = {
                let guard = self.r_lock();
                guard.format_data.clone()
            };
            if !format_data.is_empty() {
                return Ok(format_data);
            }
        }
        let volume_dir = self.get_vol_dir(volume)?;

        // Validate file path length, before reading.
        let file_path = path_join(&[&volume_dir, path]);
        check_path_length(&file_path)?;

        self.read_all_data(ctx, volume, &volume_dir, &file_path).await
    }

// ReadFile reads exactly len(buf) bytes into buf. It returns the
    // number of bytes copied. The error is EOF only if no bytes were
    // read. On return, n == len(buf) if and only if err == nil. n == 0
    // for io.EOF.
    //
    // If an EOF happens after reading some but not all the bytes,
    // ReadFile returns ErrUnexpectedEOF.
    //
    // If the BitrotVerifier is not nil or not verified ReadFile
    // tries to verify whether the disk has bitrot.
    //
    // Additionally ReadFile also starts reading from an offset. ReadFile
    // semantics are same as io.ReadFull.
    pub async fn read_file(&self, _ctx: &Ctx, target: &StoragePath, destination: FileSlice<'_>, verifier: Option<&mut BitrotVerifier>) -> Result<i64> {
        let (volume, path, offset, buffer) = (target.volume.as_str(), target.path.as_str(), destination.offset, destination.buf);
        if offset < 0 {
            return Err(RequestError::InvalidArgument.into());
        }

        let volume_dir = self.get_vol_dir(volume)?;

        // Stat a volume entry.
        self.check_volume_access(volume, &volume_dir, StorageError::FileAccessDenied)?;

        // Validate effective path length before reading.
        let file_path = path_join(&[&volume_dir, path]);
        check_path_length(&file_path)?;

        // Open the file for reading.
        // Close the file descriptor: defer file.Close() -- closed on drop
        let file = open_file(&*self.host, &file_path, READ_MODE, FileMode(0o666)).map_err(read_file_open_error)?;

        let state = file.metadata()?;

        // Verify it is a regular file, otherwise subsequent Seek is
        // undefined.
        if !state.is_file() {
            return Err(StorageError::IsNotRegular.into());
        }

        let Some(verifier) = verifier else {
            let n = fsops::read_at(&file, buffer, offset as u64)?;
            if n == 0 && !buffer.is_empty() {
                return Err(std::io::Error::from(std::io::ErrorKind::UnexpectedEof).into());
            }
            return Ok(n as i64);
        };
        read_verified(file, buffer, offset, verifier)
    }

pub(crate) fn open_file_direct(&self, path: &str, mode: i32) -> Result<std::fs::File> {
        open_file_direct_io(&*self.host, path, mode, FileMode(0o666)).map_err(direct_open_error)
    }

pub(crate) fn open_file_sync(&self, file_path: &str, mode: i32, skip_parent: &str) -> Result<std::fs::File> {
        self.open_file(file_path, mode | WRITE_MODE, skip_parent)
    }
}
