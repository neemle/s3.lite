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
use crate::cmd::xl_storage::constants::ALMOST_FILLED_PERCENT;
use crate::cmd::xl_storage::format_xl::{check_path_length, is_valid_volname, refresh_disk_info};
use crate::cmd::xl_storage::error_glob::map_os_error;
use crate::cmd::xl_storage::xl_storage::XlStorage;
use crate::cmd::xl_storage::direct_write::DirectWrite;

// newXLStorageDiskInfoCache initializes the DiskInfo cache of a set up xlStorage.
pub(super) fn new_xl_storage_disk_info_cache(storage: &Arc<XlStorage>) {
    // Initialize DiskInfo cache
    let ws = Arc::downgrade(storage);
    storage.disk_info_cache.init_once(Duration::from_secs(1), cachevalue::Opts::default(),
        Arc::new(move || -> Result<DiskInfo> {
            let storage = ws.upgrade().ok_or_else(|| anyhow!("xlStorage dropped"))?;
            refresh_disk_info(&storage)
        }),
    );
}

// Tells if the drive is a root drive: below the S3LITE_ROOTDISK_THRESHOLD_SIZE size or on the root disk.
fn is_root_drive(host: &dyn XlStorageHost, drive_path: &str, total: u64) -> Result<bool> {
    if host.root_disk_threshold() > 0 {
        // Use S3LITE_ROOTDISK_THRESHOLD_SIZE to figure out if
        // this disk is a root disk. treat those disks with
        // size less than or equal to the threshold as rootDrives.
        return Ok(total <= host.root_disk_threshold());
    }
    disk::is_root_disk(drive_path, SLASH_SEPARATOR)
}

// The storage error of an error of getDiskInfo.
pub(super) fn disk_info_err(error: Error) -> Error {
    if os_is_not_exist(&error) {
        StorageError::DiskNotFound.into()
    } else if is_sys_err_too_long(&error) {
        StorageError::FileNameTooLong.into()
    } else if is_sys_err_io(&error) {
        StorageError::FaultyDisk.into()
    } else {
        error
    }
}

// getDiskInfo returns given disk information and whether the drive is a root drive.
pub(crate) fn get_disk_info(host: &dyn XlStorageHost, drive_path: &str) -> Result<(disk::Info, bool)> {
    check_path_length(drive_path)?;
    let info = disk::get_info(drive_path).map_err(disk_info_err)?;
    let root_drive = !host.is_cicd() && !host.is_erasure_sd() && is_root_drive(host, drive_path, info.total).map_err(disk_info_err)?;
    Ok((info, root_drive))
}

// The storage error of an error of reading the volumes of a drive.
pub(super) fn list_vols_err(err: Error) -> Error {
    if s3lite_errkit::has(&err, &StorageError::FileAccessDenied) {
        return StorageError::DiskAccessDenied.into();
    }
    if s3lite_errkit::has(&err, &StorageError::FileNotFound) {
        return StorageError::DiskNotFound.into();
    }
    err
}

// Parses the content of format.json of a drive.
pub(super) fn parse_format_file(bytes: &[u8]) -> Result<DiskFormat> {
    serde_json::from_slice(bytes).map_err(|err| {
        bug_log_if(&GLOBAL_CONTEXT, Some(&anyhow::Error::from(err)), &[]); // log unexpected errors
        StorageError::CorruptedFormat.into()
    })
}

// List all the volumes from drivePath.
pub fn list_vols(host: &dyn XlStorageHost, _ctx: &Ctx, dir_path: &str) -> Result<Vec<VolInfo>> {
    check_path_length(dir_path)?;
    let entries = read_dir(host, dir_path).map_err(list_vols_err)?;
    let mut vols_info: Vec<VolInfo> = Vec::with_capacity(entries.len());
    for entry in entries.iter() {
        if !has_suffix(entry, SLASH_SEPARATOR) || !is_valid_volname(&pathx::clean(entry)) {
            // Skip if entry is neither a directory not a valid volume name.
            continue;
        }
        vols_info.push(VolInfo {
            name: pathx::clean(entry),
            ..Default::default()
        });
    }
    Ok(vols_info)
}

/// Whether the free space or the free inodes of a drive are a small part of what is used (a drive that holds nothing
/// is never almost filled).
pub(super) fn almost_filled(info: &DiskInfo) -> bool {
    if info.used == 0 || info.used_inodes == 0 {
        return false;
    }
    ((info.free as f64) / (info.used as f64)) < ALMOST_FILLED_PERCENT || ((info.free_inodes as f64) / (info.used_inodes as f64)) < ALMOST_FILLED_PERCENT
}

// The error of DeleteVersion for an xl.meta without any version.
pub(super) fn version_not_found_err(file_info: &FileInfo) -> Error {
    if file_info.version_id != "" {
        return StorageError::FileVersionNotFound.into();
    }
    StorageError::FileNotFound.into()
}

// The error of renameLegacyMetadata for an error of renaming xl.json to xl.meta.
pub(super) fn rename_legacy_err(err: Error, src_file_path: &str, dst_file_path: &str) -> Error {
    if is_sys_err_not_dir(&err) || is_sys_err_path_not_found(&err) {
        return StorageError::FileNotFound.into();
    }
    if is_sys_err_cross_device(&err) {
        return anyhow!("{} ({})->({})", StorageError::CrossDeviceLink, src_file_path, dst_file_path);
    }
    if os_is_not_exist(&err) {
        return StorageError::FileNotFound.into();
    }
    err
}

/// The storage error of an error of opening a file for writing through O_DIRECT.
pub(super) fn direct_open_error(err: Error) -> Error {
    if is_sys_err_invalid_arg(&err) {
        StorageError::UnsupportedDisk.into()
    } else if is_sys_err_not_dir(&err) {
        StorageError::DiskNotDir.into()
    } else if os_is_not_exist(&err) {
        StorageError::DiskNotFound.into()
    } else {
        map_os_error(err, StorageError::DiskAccessDenied)
    }
}

/// The storage error of an error of opening a file for writing; one of the parents being a file (so that the path
/// cannot be verified) is an access error as well.
pub(super) fn write_open_error(err: Error) -> Error {
    if is_sys_err_is_dir(&err) {
        StorageError::IsNotRegular.into()
    } else if is_sys_err_not_dir(&err) {
        StorageError::FileAccessDenied.into()
    } else {
        map_os_error(err, StorageError::FileAccessDenied)
    }
}

/// commonOpenError maps the open errors every read-side open handles alike; any other error passes through.
pub(crate) fn common_open_error(err: Error) -> Error {
    map_os_error(err, StorageError::FileAccessDenied)
}

/// readFileOpenError maps the error of opening the file of ReadFile.
pub(super) fn read_file_open_error(err: Error) -> Error {
    if os_is_not_exist(&err) {
        StorageError::FileNotFound.into()
    } else if is_sys_err_not_dir(&err) {
        StorageError::FileAccessDenied.into()
    } else {
        common_open_error(err)
    }
}

/// readVerified reads `buffer` at `offset` of `file` while hashing the whole file; a mismatch of the sum is bitrot.
pub(super) fn read_verified(mut file: std::fs::File, buffer: &mut [u8], offset: i64, verifier: &mut BitrotVerifier) -> Result<i64> {
    let mut hasher = verifier.algorithm.new();
    std::io::copy(&mut std::io::Read::take(&mut file, offset.max(0) as u64), &mut hasher)?;
    std::io::Read::read_exact(&mut file, buffer)?;
    hasher.write_from(buffer)?;
    std::io::copy(&mut file, &mut hasher)?;

    if hasher.sum(&[]) != verifier.sum {
        return Err(StorageError::FileCorrupt.into());
    }

    Ok(buffer.len() as i64)
}

/// checkWritten verifies that exactly `target.fileSize` bytes were written (a negative size accepts any amount).
pub(super) fn check_written(written: i64, target: &DirectWrite<'_>) -> Result<()> {
    let file_size = target.file_size;
    if file_size < 0 || written == file_size {
        return Ok(());
    }
    let error = if written < file_size { StorageError::LessData } else { StorageError::MoreData };
    Err(error.into())
}

/// deleteFileError is the outcome of deleteFile for a failed removal: a non-empty directory or a missing file is not an
/// error (a non-empty directory with a trailing slash means an empty prefix), anything else maps to a storage error.
pub(super) fn delete_file_error(err: Error, delete_path: &str) -> Result<()> {
    if is_sys_err_not_empty(&err) {
        // if object is a directory, but if its not empty
        // return FileNotFound to indicate its an empty prefix.
        if has_suffix(delete_path, SLASH_SEPARATOR) {
            return Err(StorageError::FileNotFound.into());
        }
        // Ignore errors if the directory is not empty. The server relies on
        // this functionality, and sometimes uses recursion that should not
        // error on parent directories.
        return Ok(());
    }
    if os_is_not_exist(&err) || s3lite_errkit::has(&err, &StorageError::FileNotFound) {
        return Ok(());
    }
    Err(map_os_error(err, StorageError::FileAccessDenied))
}

/// dataPaths are the source and destination data dirs of a rename, empty when the version has no data dir to move.
pub(super) fn data_paths(file_info: &FileInfo, src_dir: &str, dst_dir: &str, mv: &RenameMove) -> (String, String) {
    let data_dir = if file_info.is_remote() { String::new() } else { retain_slash(&file_info.data_dir) };
    if data_dir == "" {
        return (String::new(), String::new());
    }
    (
        retain_slash(&path_join(&[src_dir, &mv.src.path, &data_dir])),
        // make sure to always use path.Join here, do not use pathJoin as
        // it would additionally add `/` at the end and it comes in the
        // way of renameAll(), parentDir creation.
        pathx::join(&[dst_dir, &mv.dst.path, &data_dir]),
    )
}

/// ctxCanceledErr is the error of a canceled context.
pub(super) fn ctx_canceled_err(ctx: &Ctx) -> Error {
    anyhow::Error::from(ctx.err().unwrap_or(s3lite_ctx::CtxError::Canceled))
}

/// replaceVersionData drops the data of the version that `reqVID` replaces, when no other version shares it, and
/// reports its data dir in `res.OldDataDir` unless healing.
pub(super) fn replace_version_data(xl_meta: &mut XlMetaV2, req_vid: &str, healing: bool, res: &mut RenameDataResp) {
    // Replace the data of null version or any other existing version-id
    let Ok((_, ver)) = xl_meta.find_version_str(req_vid) else {
        return;
    };
    let data_dir = ver.get_data_dir();
    if data_dir == "" || xl_meta.shared_data_dir_count_str(req_vid, &data_dir) != 0 {
        return;
    }
    // Purge the destination path as we are not preserving anything
    // versioned object was not requested.
    // If healing, the old destination path is same as new destination path
    // there is nothing to purge, avoid setting OldDataDir at that point.
    if !healing {
        res.old_data_dir = data_dir.clone();
        xl_meta.data.remove(&[req_vid, &data_dir]);
    }
}
