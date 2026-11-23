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
use crate::cmd::xl_storage::constants::ALIGNED_BUF;
use crate::cmd::xl_storage::format_xl::check_path_length;
use crate::cmd::xl_storage::xl_storage_format_state::XlStorageFormatState;

// xlStorage - implements StorageAPI interface.
pub struct XlStorage {
    // Indicate of NSScanner is in progress in this disk
    pub scanning: AtomicI32,

    pub drive_path: String,
    pub endpoint: Endpoint,
    /// What the drive reads from the server that owns it (config values, trace bus, OS counters, engine hooks).
    pub host: Arc<dyn XlStorageHost>,
    /// The system directory of this deployment (`format.json`, `config/`, `tmp/`, `multipart/` live below it).
    pub sys: SysDirs,

    pub global_sync: bool,
    pub o_direct: bool, // indicates if this disk supports ODirect

    pub format_file: String,

    pub disk_info_cache: Arc<cachevalue::Cache<DiskInfo>>,
    // embedded sync.RWMutex; Go keeps the fields it guards (diskID, formatFileInfo, formatLegacy,
    // formatLastCheck, formatData) next to it, they are folded into the lock here.
    pub rw_mutex: parking_lot::RwLock<XlStorageFormatState>,

    pub nr_requests: u64,
    pub major: u32,
    pub minor: u32,
    pub fs_type: String,

    pub immediate_purge: mpsc::Sender<String>,
    // receiving half of immediatePurge (Go channel is bidirectional)
    pub immediate_purge_rx: parking_lot::Mutex<Option<mpsc::Receiver<String>>>,
    pub immediate_purge_cancel: Ctx,

    // mutex to prevent concurrent read operations overloading walks.
    pub rotational: bool,
    pub walk_mu: Option<Arc<tokio::sync::Mutex<()>>>,
    pub walk_read_mu: Option<Arc<tokio::sync::Mutex<()>>>,
}

impl XlStorage {
// embedded sync.RWMutex methods
    pub fn r_lock(&self) -> parking_lot::RwLockReadGuard<'_, XlStorageFormatState> {
        self.rw_mutex.read()
    }

pub fn lock_exclusive(&self) -> parking_lot::RwLockWriteGuard<'_, XlStorageFormatState> {
        self.rw_mutex.write()
    }
}

impl XlStorage {
// Implements stringer compatible interface.
    pub fn string(&self) -> String {
        self.drive_path.clone()
    }

pub fn hostname(&self) -> String {
        self.endpoint.host.clone()
    }

pub fn endpoint(&self) -> Endpoint {
        self.endpoint.clone()
    }

pub fn close(&self) -> Result<()> {
        (self.immediate_purge_cancel).cancel();
        Ok(())
    }

pub fn last_conn(&self) -> Timestamp {
        Timestamp::default()
    }

pub fn is_local(&self) -> bool {
        true
    }

// Retrieve location indexes.
    pub fn get_disk_loc(&self) -> (isize, isize, isize) {
        (self.endpoint.pool_idx as isize, self.endpoint.set_idx as isize, self.endpoint.disk_idx as isize)
    }

pub fn healing(&self) -> Option<HealingTracker> {
        let healing_file = path_join(&[&self.drive_path, self.sys.meta(), BUCKET_META_PREFIX, HEALING_TRACKER_FILENAME]);
        let bytes = match std::fs::read(&healing_file) {
            Ok(bytes) => bytes,
            Err(err) => {
                let err: Error = err.into();
                if !os_is_not_exist(&err) {
                    internal_log_if(&GLOBAL_CONTEXT, Some(&anyhow!("unable to read {healing_file}: {err}")), &[]);
                }
                return None;
            }
        };
        if bytes.is_empty() {
            internal_log_if(&GLOBAL_CONTEXT, Some(&anyhow!("{healing_file} is empty")), &[]);
            // 'healing.bin' might be truncated
            return None;
        }
        let mut tracker = new_healing_tracker();
        let result = tracker.unmarshal_msg(&bytes);
        internal_log_if(&GLOBAL_CONTEXT, result.as_ref().err(), &[]);
        Some(tracker)
    }

// checkODirectDiskSupport asks the disk to write some data
    // with O_DIRECT support, return an error if any and return
    // StorageError::UnsupportedDisk if there is no O_DIRECT support
    pub(crate) fn check_o_direct_disk_support(&self, fs_type: &str) -> Result<()> {
        // We know XFS already supports O_DIRECT no need to check.
        if fs_type == "XFS" {
            return Ok(());
        }

        // For all other FS pay the price of not using our recommended filesystem.

        // Check if backend is writable and supports O_DIRECT
        let uuid = must_get_uuid();
        let file_path = path_join(&[&self.drive_path, self.sys.trash(), &(".writable-check-".to_string() + &uuid + ".tmp")]);

        // Create top level directories if they don't exist.
        // with mode 0o777 mkdir honors system umask.
        let _ = make_all_directories(&*self.host, &pathx::dir(&file_path), FileMode(0o777), &self.drive_path); // don't need to fail here

        let mut w = self.open_file_direct(&file_path, oflag::CREATE | oflag::WRONLY | oflag::EXCL)?;
        let mut err = std::io::Write::write_all(&mut w, &ALIGNED_BUF).map_err(Error::from);
        let _ = fsops::close(w);
        if let Err(error) = &err
            && is_sys_err_invalid_arg(error) {
                err = Err(StorageError::UnsupportedDisk.into());
            }
        err
    }

/// Reads the xl.meta of an object without its inline data.
    pub async fn read_metadata(&self, ctx: &Ctx, item_path: &str) -> Result<Vec<u8>> {
        let (buffer, _) = self.read_metadata_with_dm_time(ctx, item_path)?;
        Ok(buffer)
    }

// readsMetadata and returns disk mTime information for xl.meta
    pub(crate) fn read_metadata_with_dm_time(&self, ctx: &Ctx, item_path: &str) -> Result<(Vec<u8>, Timestamp)> {
        if context_canceled(ctx) {
            return Err(anyhow::Error::from(ctx.err().unwrap_or(s3lite_ctx::CtxError::Canceled)).into());
        }

        check_path_length(item_path)?;

        let mut f = open_file(&*self.host, item_path, READ_MODE, FileMode(0o666))?;
        // defer f.Close()
        let stat = f.metadata()?;
        if stat.is_dir() {
            return Err(anyhow::Error::from(std::io::Error::from_raw_os_error(libc::EISDIR)).context(format!("open {item_path}")));
        }
        let buffer = match read_xl_meta_no_data(&mut f, stat.len() as i64) {
            Ok(bytes) => bytes,
            Err(err) => {
                return Err(anyhow!("{err} -> {item_path}"));
            }
        };
        Ok((buffer, mod_time(&stat)))
    }
}

impl XlStorage {
// WalkDir streams a sorted listing of a directory of this drive to `wr`. The walker (metacache entries, writer and
    // stream format) is the engine's, `XlStorageHost::walk_dir`.
    pub async fn walk_dir(&self, ctx: &Ctx, options: WalkDirOptions, wr: WalkDirWriter) -> Result<()> {
        self.host.walk_dir(self, ctx, options, wr).await
    }

// NSScanner runs the data scanner over this drive. The scan itself needs the lifecycle, replication, object-lock and
    // versioning services of the server, so it is the engine's hook (`XlStorageHost::ns_scanner`); the drive only keeps the
    // "scanning" count that `DiskInfo` reports.
    pub async fn ns_scanner(self: &Arc<Self>, ctx: &Ctx, request: NsScanRequest) -> Result<DataUsageCache> {
        self.scanning.fetch_add(1, Ordering::SeqCst);
        let _scanning_guard = scopeguard::guard((), |_| {
            self.scanning.fetch_add(-1, Ordering::SeqCst);
        });
        self.host.ns_scanner(self, ctx, request).await
    }

// The counter kept in an extended attribute of the format file, zero when there is none (or it is malformed).
    pub(super) fn read_counter(&self, attribute: &str) -> u64 {
        let buffer = xattr::get(&self.format_file, attribute).ok().flatten().unwrap_or_default();
        buffer.first_chunk::<8>().map_or(0, |bytes| u64::from_le_bytes(*bytes))
    }

pub(crate) fn get_delete_attribute(&self) -> u64 {
        self.read_counter("user.total_deletes")
    }

pub(crate) fn get_write_attribute(&self) -> u64 {
        self.read_counter("user.total_writes")
    }

pub fn set_delete_attribute(&self, delete_count: u64) -> Result<()> {
        let attribute = "user.total_deletes";

        Ok(xattr::set(&self.format_file, attribute, &delete_count.to_le_bytes())?)
    }

pub(crate) fn set_write_attribute(&self, write_count: u64) -> Result<()> {
        let attribute = "user.total_writes";

        Ok(xattr::set(&self.format_file, attribute, &write_count.to_le_bytes())?)
    }

// DiskInfo provides current information about disk space usage,
    // total free inodes and underlying filesystem.
    pub async fn disk_info(&self, _ctx: &Ctx, _: DiskInfoOptions) -> Result<DiskInfo> {
        let mut info = self.disk_info_cache.get_with_ctx()?;
        info.nr_requests = self.nr_requests;
        info.rotational = self.rotational;
        info.mount_path = self.drive_path.clone();
        info.endpoint = self.endpoint.string();
        info.scanning = self.scanning.load(Ordering::SeqCst) == 1;
        Ok(info)
    }

// getVolDir - will convert incoming volume names to
    // corresponding valid volume names on the backend in a platform
    // compatible way for all operating systems. If volume is not found
    // an error is generated.
    pub fn get_vol_dir(&self, volume: &str) -> Result<String> {
        if volume == "" || volume == "." || volume == ".." {
            return Err(StorageError::VolumeNotFound.into());
        }
        // Reject traversal smuggled inside the volume name itself, e.g. "../" or
        // "..\", which the equality checks above do not catch.
        //
        // This must be evaluated on the raw argument and never on the joined
        // result: pathJoin() below runs path.Clean() against an absolute
        // drivePath, and Clean() *erases* leading ".." on an absolute path
        // ("/drive/../../etc" becomes "/etc"), so a check placed after the join
        // would silently accept an escaped path.
        //
        // This is also the only containment control covering callers that never
        // reach storageRESTServer.getStorage() - notably the peer-S3 bucket RPCs
        // (MakeBucket/HeadBucket/DeleteBucket/HealBucket), which drive
        // MakeVol/StatVol/DeleteVol straight off globalLocalDrivesMap.
        if has_bad_path_component(volume) {
            return Err(StorageError::VolumeNotFound.into());
        }
        let volume_dir = path_join(&[&self.drive_path, volume]);
        Ok(volume_dir)
    }
}
