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
use crate::cmd::xl_storage::error_glob::{convert_access_error, glob_star, map_os_error, rename_part_error};
use crate::cmd::xl_storage::xl_storage::XlStorage;
use crate::cmd::xl_storage::bitrot_spec::BitrotSpec;

impl XlStorage {
// RenamePart - rename part path to destination path atomically, this is meant to be used
    // only with multipart API
    pub(crate) async fn rename_part(&self, ctx: &Ctx, mv: &RenameMove, metadata: Vec<u8>, skip_parent: &str) -> Result<()> {
        let (src_path, dst_path) = (mv.src.path.as_str(), mv.dst.path.as_str());
        let (src_volume_dir, dst_volume_dir) = self.rename_volume_dirs(mv)?;

        // either source or destination is a directory return error.
        if has_suffix(src_path, SLASH_SEPARATOR) || has_suffix(dst_path, SLASH_SEPARATOR) {
            return Err(StorageError::FileAccessDenied.into());
        }

        let src_file_path = pathx::join(&[src_volume_dir.as_str(), src_path]);
        check_path_length(&src_file_path)?;

        let dst_file_path = pathx::join(&[dst_volume_dir.as_str(), dst_path]);
        check_path_length(&dst_file_path)?;
        // when skipParent is from rpc. it’s ok for not adding another rpc HandlerID like HandlerRenamePart2
        // For this case, skipParent is empty, destBaseDir is equal to dstVolumeDir, that behavior is the same as the previous one
        let dest_base_dir = pathx::join(&[dst_volume_dir.as_str(), skip_parent]);
        check_path_length(&dest_base_dir)?;

        rename_all(&*self.host, &src_file_path, &dst_file_path, &dest_base_dir).map_err(rename_part_error)?;

        if let Err(error) = self.write_all(ctx, &mv.dst.volume, &(dst_path.to_string() + ".meta"), metadata).await {
            return Err(os_err_to_file_err(Some(error)).unwrap());
        }

        self.remove_empty_src_parent(&src_volume_dir, &src_file_path).await;

        Ok(())
    }

// RenameFile - rename source path to destination path atomically.
    pub(crate) async fn rename_file(&self, _ctx: &Ctx, mv: &RenameMove) -> Result<()> {
        let (src_path, dst_path) = (mv.src.path.as_str(), mv.dst.path.as_str());
        let (src_volume_dir, dst_volume_dir) = self.rename_volume_dirs(mv)?;
        let src_is_dir = has_suffix(src_path, SLASH_SEPARATOR);
        let dst_is_dir = has_suffix(dst_path, SLASH_SEPARATOR);
        // Either src and dst have to be directories or files, else return error.
        if src_is_dir != dst_is_dir {
            return Err(StorageError::FileAccessDenied.into());
        }
        let src_file_path = pathx::join(&[src_volume_dir.as_str(), src_path]);
        check_path_length(&src_file_path)?;
        let dst_file_path = pathx::join(&[dst_volume_dir.as_str(), dst_path]);
        check_path_length(&dst_file_path)?;
        if src_is_dir {
            self.clear_empty_dir_destination(&dst_file_path)?;
        }

        if let Err(error) = rename_all(&*self.host, &src_file_path, &dst_file_path, &dst_volume_dir) {
            if is_sys_err_not_empty(&error) || is_sys_err_not_dir(&error) {
                return Err(StorageError::FileAccessDenied.into());
            }
            return Err(os_err_to_file_err(Some(error)).unwrap());
        }

        self.remove_empty_src_parent(&src_volume_dir, &src_file_path).await;

        Ok(())
    }

/// renameVolumeDirs resolves the source and destination volume directories of a rename and checks both volumes.
    pub(super) fn rename_volume_dirs(&self, mv: &RenameMove) -> Result<(String, String)> {
        let src_volume_dir = self.get_vol_dir(&mv.src.volume)?;
        let dst_volume_dir = self.get_vol_dir(&mv.dst.volume)?;
        self.check_rename_volume(&mv.src.volume, &src_volume_dir)?;
        self.check_rename_volume(&mv.dst.volume, &dst_volume_dir)?;
        Ok((src_volume_dir, dst_volume_dir))
    }

/// checkRenameVolume stats a volume entry of a rename: a missing volume is VolumeNotFound.
    pub(super) fn check_rename_volume(&self, volume: &str, volume_dir: &str) -> Result<()> {
        if self.skip_access_checks(volume) {
            return Ok(());
        }
        check_access(&*self.host, volume_dir).map_err(|error| convert_access_error(error, StorageError::VolumeAccessDenied))
    }

/// clearEmptyDirDestination prepares the destination of a directory rename: it must be absent or an empty
    /// directory, since an empty directory represents an empty object directory and may be overwritten.
    pub(super) fn clear_empty_dir_destination(&self, dst_file_path: &str) -> Result<()> {
        let dir_info = match lstat(&*self.host, dst_file_path) {
            Ok(dir_info) => dir_info,
            Err(error) if os_is_not_exist(&error) => return Ok(()),
            Err(error) => return Err(map_os_error(error, StorageError::FileAccessDenied)),
        };
        if !dir_info.is_dir() {
            return Err(StorageError::FileAccessDenied.into());
        }
        remove_entries(&*self.host, dst_file_path).map_err(|error| {
            if is_sys_err_not_empty(&error) || is_sys_err_not_dir(&error) {
                StorageError::FileAccessDenied.into()
            } else {
                map_os_error(error, StorageError::FileAccessDenied)
            }
        })
    }

/// removeEmptySrcParent removes the parent directory of a renamed source file if it is empty.
    pub(super) async fn remove_empty_src_parent(&self, src_volume_dir: &str, src_file_path: &str) {
        let parent_dir = pathx::dir(src_file_path);
        let _ = self.delete_file(src_volume_dir, &parent_dir, false, false).await;
    }

pub(crate) async fn bitrot_verify(&self, ctx: &Ctx, part_path: &str, spec: BitrotSpec<'_>) -> Result<()> {
        // Open the file for reading.
        let file = open_file(&*self.host, part_path, READ_MODE, FileMode(0o666)).map_err(|error| os_err_to_file_err(Some(error)).unwrap())?;

        // Close the file descriptor.
        // defer file.Close() -- closed on drop
        let size = file.metadata()?.len() as i64;
        // bitrotVerify reads asynchronously; the (health-tracked) std reader is read inline.
        let mut reader = s3lite_rt::io::BlockingRead(disk_health_reader(ctx, Box::new(file)));
        let stream = BitrotStreamSpec { want_size: size, part_size: spec.part_size, shard_size: spec.shard_size, algo: spec.algo };
        bitrot_verify(&mut reader, stream, spec.sum).await
    }

pub(crate) async fn verify_file(&self, ctx: &Ctx, volume: &str, path: &str, file_info: FileInfo) -> Result<Box<CheckPartsResp>> {
        let volume_dir = self.get_vol_dir(volume)?;

        // Stat a volume entry.
        self.check_volume_access(volume, &volume_dir, StorageError::VolumeAccessDenied)?;

        // See CheckParts: metadata already on disk can carry this even though the
        // boundary now refuses it.
        if file_info.has_negative_part_size() {
            return Err(StorageError::FileCorrupt.into());
        }

        let mut response = CheckPartsResp {
            // By default, the result is unknown per part
            results: vec![0; file_info.parts.len()],
        };

        for (i, part) in file_info.parts.iter().enumerate() {
            let part_path = path_join(&[&volume_dir, path, &file_info.data_dir, &format!("part.{}", part.number)]);
            response.results[i] = self.verify_part(ctx, &part_path, &file_info, part).await;
        }

        Ok(Box::new(response))
    }

/// verifyPart checks the bitrot of one part file and returns its check result, logging unknown errors.
    pub(super) async fn verify_part(&self, ctx: &Ctx, part_path: &str, file_info: &FileInfo, part: &ObjectPartInfo) -> i32 {
        let erasure = &file_info.erasure;
        let checksum_info = erasure.get_checksum_info(part.number as i64);
        let spec = BitrotSpec {
            part_size: erasure.shard_file_size(part.size),
            algo: checksum_info.algorithm,
            sum: &checksum_info.hash,
            shard_size: erasure.shard_size(),
        };
        let error = self.bitrot_verify(ctx, part_path, spec).await.err();

        let result = conv_part_err_to_int(error.as_ref());

        // Only log unknown errors
        if result == CHECK_PART_UNKNOWN && !error.as_ref().is_some_and(|failure| s3lite_errkit::has(failure, &StorageError::FileAccessDenied)) {
            logger::get_req_info(ctx).append_tags("disk", &self.string());
            storage_log_once_if(ctx, error.as_ref(), part_path, &[]);
        }
        result
    }

pub async fn read_parts(&self, ctx: &Ctx, volume: &str, part_meta_paths: Vec<String>) -> Result<Vec<Option<Box<ObjectPartInfo>>>> {
        let volume_dir = self.get_vol_dir(volume)?;

        let mut parts: Vec<Option<Box<ObjectPartInfo>>> = Vec::with_capacity(part_meta_paths.len());
        for part_meta_path in part_meta_paths.iter() {
            parts.push(Some(Box::new(self.read_part_info(ctx, volume, &volume_dir, part_meta_path).await)));
        }
        disk_health_check_ok(ctx, None);
        Ok(parts)
    }

/// readPartInfo reads one part's metadata file; a failure is reported in the `Error` of the returned info.
    pub(super) async fn read_part_info(&self, ctx: &Ctx, volume: &str, volume_dir: &str, part_meta_path: &str) -> ObjectPartInfo {
        // fmt.Sscanf(pathutil.Base(partMetaPath), "part.%d.meta", &partNumber)
        let part_number: usize = pathx::base(part_meta_path)
            .strip_prefix("part.")
            .and_then(|name| name.strip_suffix(".meta"))
            .and_then(|n| n.parse::<usize>().ok())
            .unwrap_or(0);
        let failed = |message: String| ObjectPartInfo { error: message, number: part_number, ..Default::default() };

        if context_canceled(ctx) {
            return failed(ctx.err().map(|error| error.to_string()).unwrap_or_default());
        }

        let part_file = path_join(&[volume_dir, &pathx::dir(part_meta_path), &format!("part.{part_number}")]);
        if let Err(err) = check_access(&*self.host, &part_file) {
            return failed(err.to_string());
        }

        let data = match self.read_all_data(ctx, volume, volume_dir, &path_join(&[volume_dir, part_meta_path])).await {
            Ok(data) => data,
            Err(err) => return failed(err.to_string()),
        };

        let mut pinfo = ObjectPartInfo::default();
        match pinfo.unmarshal_msg(&data) {
            Ok(_) => pinfo,
            Err(err) => failed(err.to_string()),
        }
    }

pub(crate) async fn stat_info_file(&self, _ctx: &Ctx, volume: &str, path: &str, glob: bool) -> Result<Vec<StatInfo>> {
        let mut stat: Vec<StatInfo> = Vec::new();
        let volume_dir = self.get_vol_dir(volume)?;

        let files: Vec<String> = if glob {
            glob_star(&pathx::join(&[volume_dir.as_str(), path]))?
        } else {
            vec![path_join(&[&volume_dir, path])]
        };
        for file_path in files.iter() {
            check_path_length(file_path)?;
            let Ok(state) = lstat(&*self.host, file_path) else {
                // Stat a volume entry.
                self.check_volume_access(volume, &volume_dir, StorageError::VolumeAccessDenied)?;
                return Err(StorageError::PathNotFound.into());
            };
            stat.push(StatInfo {
                name: pathx::rel(&volume_dir, file_path).unwrap_or_else(|_| file_path.clone()),
                size: state.len() as i64,
                dir: state.is_dir(),
                mode: s3lite_sysio::fsmode::FileMode::from_metadata(&state).0,
                mod_time: mod_time(&state),
            });
        }
        Ok(stat)
    }
}
