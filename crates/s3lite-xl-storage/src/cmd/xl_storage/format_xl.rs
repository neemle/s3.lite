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
use crate::cmd::xl_storage::err_error::{get_disk_info, new_xl_storage_disk_info_cache};
use crate::cmd::xl_storage::xl_storage_format_state::XlStorageFormatState;
use crate::cmd::xl_storage::xl_storage::XlStorage;

// isValidVolname verifies a volname name in accordance with object
// layer requirements.
pub(crate) fn is_valid_volname(volname: &str) -> bool {
    volname.len() >= 3
}

// checkPathLength - returns error if given path name length more than 255
pub(crate) fn check_path_length(path_name: &str) -> Result<()> {
    // We reject paths if they are just '.', '..' or '/'
    if matches!(path_name, "." | ".." | SLASH_PATH_SEPARATOR) {
        return Err(StorageError::FileAccessDenied.into());
    }

    // Check each path segment length is > 255, look for this value as NAME_MAX in
    // /usr/include/linux/limits.h
    if path_name.split('/').any(|segment| segment.chars().count() > 255) {
        return Err(StorageError::FileNameTooLong.into());
    }
    Ok(())
}

pub(crate) fn get_valid_path(host: &dyn XlStorageHost, path: &str) -> Result<String> {
    if path.is_empty() {
        return Err(RequestError::InvalidArgument.into());
    }

    // Disallow relative paths, figure out absolute paths.
    let path = pathx::abs(path)?;

    match lstat(host, &path) {
        Ok(file_info) if !file_info.is_dir() => Err(StorageError::DiskNotDir.into()),
        Ok(_) => Ok(path),
        // Disk not found create it.
        Err(error) if os_is_not_exist(&error) => make_all_directories(host, &path, FileMode(0o777), "").map(|()| path),
        Err(error) => Err(error),
    }
}

// Make Erasure backend meta volumes.
pub(crate) async fn make_format_erasure_meta_volumes(disk: &XlStorage) -> Result<()> {
    let sys = &disk.sys;
    let volumes: Vec<String> = vec![
        sys.trash().to_string(), // creates <sys>/tmp as well as <sys>/tmp/.trash
        sys.multipart().to_string(), // creates <sys>/multipart
        sys.buckets().to_string(), // creates <sys>/buckets
        sys.config().to_string(), // creates <sys>/config
    ];
    // Attempt to create s3.lite internal buckets.
    disk.make_vol_bulk(&Ctx::background(), volumes).await
}

// The xlStorage of a drive that is not set up yet (not opened, no format loaded).
fn new_xl_storage_unset(ep: &Endpoint, host: Arc<dyn XlStorageHost>, sys_dirs: SysDirs, cancel: Ctx) -> XlStorage {
    let immediate_purge_queue: usize = if host.is_testing() || host.is_cicd() { 1 } else { 100000 };
    let (purge_tx, purge_rx) = mpsc::channel::<String>(immediate_purge_queue);
    XlStorage {
        scanning: AtomicI32::new(0),
        drive_path: ep.path.clone(),
        endpoint: ep.clone(),
        global_sync: host.fs_osync(),
        host,
        sys: sys_dirs,
        o_direct: false,
        format_file: String::new(),
        disk_info_cache: cachevalue::new::<DiskInfo>(),
        rw_mutex: parking_lot::RwLock::new(XlStorageFormatState::default()),
        nr_requests: 0,
        major: 0,
        minor: 0,
        fs_type: String::new(),
        immediate_purge: purge_tx,
        immediate_purge_rx: parking_lot::Mutex::new(Some(purge_rx)),
        immediate_purge_cancel: cancel,
        // The kind of the drive is not probed (the sysfs lookup of the queue depth and the rotational flag is not made),
        // and an unknown kind counts as rotational: listings are staggered.
        rotational: true,
        walk_mu: Some(Arc::new(tokio::sync::Mutex::new(()))),
        walk_read_mu: Some(Arc::new(tokio::sync::Mutex::new(()))),
    }
}

// Initialize a new storage disk.
pub fn new_xl_storage(ep: Endpoint, clean_up: bool, host: Arc<dyn XlStorageHost>, sys_dirs: SysDirs) -> Result<Arc<XlStorage>> {
    let ctx = GLOBAL_CONTEXT.child(); let cancel = ctx.clone();

    let mut storage = new_xl_storage_unset(&ep, host, sys_dirs, cancel);

    // The struct is set up while it is still exclusively owned, the DiskInfo cache needs the shared pointer.
    new_xl_storage_inner(&mut storage, &ep, clean_up)?;
    let storage = Arc::new(storage);
    new_xl_storage_disk_info_cache(&storage);
    if clean_up {
        let cleaner = storage.clone();
        tokio::spawn(async move { cleaner.cleanup_trash_immediate_callers(&ctx).await });
    }
    Ok(storage)
}

// The result of newXLStorageInner for an error of migrating/reading format.json; a missing one is not an error.
pub(super) fn format_migrate_err(err: Error) -> Result<()> {
    if os_is_not_exist(&err) {
        return Ok(());
    }
    if os_is_permission(&err) {
        return Err(StorageError::DiskAccessDenied.into());
    }
    if is_sys_err_io(&err) {
        return Err(StorageError::FaultyDisk.into());
    }
    Err(err)
}

// Loads format.json of the drive into the state of s (empty when the drive is not formatted yet).
fn load_format_data(storage: &mut XlStorage) -> Result<()> {
    match storage.host.format_migrate(&storage.drive_path, &storage.sys) {
        Ok((format_data, format_fi)) => {
            storage.rw_mutex.get_mut().format_data = format_data;
            drop(format_fi);
            storage.rw_mutex.get_mut().format_file_info = lstat(&*storage.host, &path_join(&[&storage.drive_path, storage.sys.meta(), FORMAT_CONFIG_FILE])).ok().map(Arc::new);
        }
        Err(error) => {
            format_migrate_err(error)?;
            storage.rw_mutex.get_mut().format_data = Vec::new();
            storage.rw_mutex.get_mut().format_file_info = None;
        }
    }
    storage.format_file = path_join(&[&storage.drive_path, storage.sys.meta(), FORMAT_CONFIG_FILE]);
    Ok(())
}

// A volume formatted under another system directory name is refused before anything is created on the drive.
fn refuse_foreign_format(storage: &mut XlStorage) -> Result<()> {
    if !storage.rw_mutex.get_mut().format_data.is_empty() {
        return Ok(());
    }
    let Some(found) = s3lite_kernel::domain::kernel::sysdirs::foreign_format(std::path::Path::new(&storage.drive_path), &storage.sys) else {
        return Ok(());
    };
    let message = s3lite_kernel::domain::kernel::sysdirs::foreign_format_message(std::path::Path::new(&storage.drive_path), found, &storage.sys);
    Err(anyhow!(message))
}

// Takes the disk ID and the format state of the loaded format.json, the drive must be at the place the endpoint says.
fn apply_format_data(storage: &mut XlStorage, ep: &Endpoint) -> Result<()> {
    let format: DiskFormat = match serde_json::from_slice(&storage.rw_mutex.get_mut().format_data) {
        Ok(f) => f,
        Err(_) => return Err(StorageError::CorruptedFormat.into()),
    };
    let (set_index, n) = disk_format_index_of(&format, &format.erasure.this)?;
    let disk_id = format.erasure.this.clone();
    if (set_index as i64) != ep.set_idx || (n as i64) != ep.disk_idx {
        storage_log_once_if(&Ctx::background(),
            Some(&anyhow!("unexpected drive ordering on pool: {}: found drive at (set={}, drive={}), expected at (set={}, drive={}): {}({}): {}",
                units::ordinal(ep.pool_idx + 1), units::ordinal(set_index + 1), units::ordinal(n + 1), units::ordinal(ep.set_idx + 1), units::ordinal(ep.disk_idx + 1),
                storage.string(), storage.rw_mutex.get_mut().disk_id, StorageError::InconsistentDisk)), "drive-order-format-json", &[]);
        return Err(StorageError::InconsistentDisk.into());
    }
    storage.rw_mutex.get_mut().disk_id = disk_id;
    storage.rw_mutex.get_mut().format_last_check = Timestamp::now();
    storage.rw_mutex.get_mut().format_legacy = format.legacy();
    Ok(())
}

// Return an error if ODirect is not supported. Single disk will have
// oDirect off.
fn detect_o_direct(storage: &mut XlStorage, fs_type: &str) -> Result<()> {
    if storage.host.is_erasure_sd() {
        storage.o_direct = false;
    } else {
        storage.check_o_direct_disk_support(fs_type)?;
        storage.o_direct = true;
    }
    Ok(())
}

// newXLStorageInner holds the body of newXLStorage after the struct was set up.
pub(super) fn new_xl_storage_inner(storage: &mut XlStorage, ep: &Endpoint, clean_up: bool) -> Result<()> {
    match get_valid_path(&*storage.host, &ep.path) {
        Ok(drive_path) => storage.drive_path = drive_path,
        Err(error) => {
            storage.drive_path = ep.path.clone();
            return Err(error);
        }
    }

    let (info, root_drive) = get_disk_info(&*storage.host, &storage.drive_path)?;

    storage.major = info.major;
    storage.minor = info.minor;
    storage.fs_type = info.fs_type.clone();

    if root_drive {
        return Err(StorageError::DriveIsRoot.into());
    }

    if clean_up {
        storage.host.cleanup_tmp(&storage.drive_path, &storage.sys); // cleanup any old data.
    }

    load_format_data(storage)?;
    refuse_foreign_format(storage)?;

    // Create all necessary bucket folders if possible.
    s3lite_rt::block_on(make_format_erasure_meta_volumes(storage))?;

    if !storage.rw_mutex.get_mut().format_data.is_empty() {
        apply_format_data(storage, ep)?;
    }

    detect_o_direct(storage, &info.fs_type)
}

// The DiskInfo of the drive of s as the DiskInfo cache refreshes it.
pub(super) fn refresh_disk_info(storage: &XlStorage) -> Result<DiskInfo> {
    let mut dcinfo = DiskInfo::default();
    let (di, root) = get_disk_info(&*storage.host, &storage.drive_path)?;
    dcinfo.root_disk = root;
    dcinfo.major = di.major;
    dcinfo.minor = di.minor;
    dcinfo.total = di.total;
    dcinfo.free = di.free;
    dcinfo.used = di.used;
    dcinfo.used_inodes = di.files - di.ffree;
    dcinfo.free_inodes = di.ffree;
    dcinfo.fs_type = di.fs_type;
    if root {
        return Err(StorageError::DriveIsRoot.into());
    }

    let disk_id = storage.get_disk_id();
    // Healing is 'true' when
    // - if we found an unformatted disk (no 'format.json')
    // - if we found healing tracker 'healing.bin'
    dcinfo.healing = match &disk_id {
        Err(error) => s3lite_errkit::has(error, &StorageError::UnformattedDisk),
        Ok(_) => false,
    };
    if !dcinfo.healing && storage.healing().is_some_and(|hi| !hi.finished) {
        dcinfo.healing = true;
    }

    dcinfo.id = disk_id.as_ref().map(std::clone::Clone::clone).unwrap_or_default();
    disk_id?;
    Ok(dcinfo)
}
