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
use crate::cmd::xl_storage::err_error::data_paths;
use crate::cmd::xl_storage::error_glob::add_renamed_version;
use crate::cmd::xl_storage::xl_storage::XlStorage;
use crate::cmd::xl_storage::rename_state::RenameState;

impl XlStorage {
// RenameData - rename source path to destination path atomically, metadata and data directory.
    pub async fn rename_data(&self, ctx: &Ctx, mv: &RenameMove, file_info: FileInfo, _opts: RenameOptions) -> Result<RenameDataResp> {
        let mut res = RenameDataResp::default();
        // The body of the Go function; the deferred closure runs on `err` afterwards.
        let result = self.rename_data_body(ctx, mv, &file_info, &mut res).await;

        // defer func() { ... }()
        if let Err(error) = &result {
            self.log_rename_data_error(ctx, mv, error);
        }
        if self.global_sync {
            global_sync(&*self.host);
        }
        result?;
        Ok(res)
    }

pub(super) async fn rename_data_body(&self, ctx: &Ctx, mv: &RenameMove, file_info: &FileInfo, res: &mut RenameDataResp) -> Result<()> {
        let mut state = self.plan_rename(mv, file_info)?;

        let format_legacy = {
            let guard = self.r_lock();
            guard.format_legacy
        };

        let dst_buf = self.read_dst_meta(&state, format_legacy)?;
        state.set_dst_buf(dst_buf);

        let mut xl_meta = self.load_dst_meta(ctx, &mut state, format_legacy).await?;

        if let Err(error) = add_renamed_version(&mut xl_meta, file_info, state.healing, res) {
            self.rollback_legacy(&state).await;
            return Err(error);
        }
        state.old_data_dir = res.old_data_dir.clone();

        if xl_meta.versions.len() <= 10 {
            // any number of versions beyond this is excessive
            // avoid healing such objects in this manner, let
            // it heal during the regular scanner cycle.
            // Go: `dst = slices.Grow(dst, 16); copy(dst[len(dst):], ver.header.VersionID[:])` copies into a
            // zero-length slice, so Go's Sign is always empty on the wire. Mirrored bug for bug: a non-empty Sign
            // from a Rust drive next to empty ones from Go drives makes Go's reduceCommonVersions index an empty
            // slice (binary.BigEndian.Uint64 panics) in a mixed cluster.
            res.sign = Vec::new();
        }

        let Ok(new_dst_buf) = xl_meta.append_to(meta_data_pool_get()) else {
            self.rollback_legacy(&state).await;
            return Err(StorageError::FileCorrupt.into());
        };
        // defer metaDataPoolPut(newDstBuf) -- the buffer is simply dropped on error paths below
        let committed = self.commit_rename(ctx, &state, &new_dst_buf).await;
        meta_data_pool_put(new_dst_buf);
        committed
    }

/// planRename resolves the paths of a rename and checks both volumes.
    pub(super) fn plan_rename<'a>(&self, mv: &'a RenameMove, file_info: &FileInfo) -> Result<RenameState<'a>> {
        let (src_path, dst_path) = (mv.src.path.as_str(), mv.dst.path.as_str());
        let src_volume_dir = self.get_vol_dir(&mv.src.volume)?;

        let dst_volume_dir = self.get_vol_dir(&mv.dst.volume)?;

        // Stat a volume entry.
        self.check_volume_access(&mv.src.volume, &src_volume_dir, StorageError::VolumeAccessDenied)?;
        self.check_volume_access(&mv.dst.volume, &dst_volume_dir, StorageError::VolumeAccessDenied)?;

        let src_file_path = pathx::join(&[src_volume_dir.as_str(), &path_join(&[src_path, XL_STORAGE_FORMAT_FILE])]);
        let dst_file_path = pathx::join(&[dst_volume_dir.as_str(), &path_join(&[dst_path, XL_STORAGE_FORMAT_FILE])]);

        let (src_data_path, dst_data_path) = data_paths(file_info, &src_volume_dir, &dst_volume_dir, mv);

        check_path_length(&src_file_path)?;

        check_path_length(&dst_file_path)?;

        let data_not_inline = src_data_path != "" && file_info.data.as_ref().map_or(0, std::vec::Vec::len) == 0 && file_info.size > 0;
        Ok(RenameState {
            mv,
            dst_object_dir: path_join(&[&dst_volume_dir, dst_path]),
            src_volume_dir,
            dst_volume_dir,
            src_file_path,
            dst_file_path,
            src_data_path,
            dst_data_path,
            dst_buf: Vec::new(),
            skip_parent: String::new(),
            legacy_data_path: String::new(),
            legacy_entries: Vec::new(),
            legacy_preserved: false,
            healing: file_info.healing(),
            data_not_inline,
            old_data_dir: String::new(),
        })
    }

/// readDstMeta reads the current xl.meta of the destination; none yet gives an empty buffer. With the legacy
    /// format enabled a legacy xl.json is renamed into place first.
    pub(super) fn read_dst_meta(&self, state: &RenameState<'_>, format_legacy: bool) -> Result<Vec<u8>> {
        let error = match xioutil::read_file(&state.dst_file_path) {
            Ok(bytes) => return Ok(bytes),
            Err(error) => error,
        };
        // handle situations when dstFilePath is 'file'
        // for example such as someone is trying to
        // upload an object such as `prefix/object/xl.meta`
        // where `prefix/object` is already an object
        if is_sys_err_not_dir(&error) {
            return Err(StorageError::FileAccessDenied.into());
        }
        if !os_is_not_exist(&error) {
            return Err(os_err_to_file_err(Some(error)).unwrap());
        }
        if !format_legacy {
            return Ok(Vec::new());
        }
        // StorageError::FileNotFound comes here.
        match self.rename_legacy_metadata(&state.dst_volume_dir, &state.mv.dst.path) {
            Err(error) if s3lite_errkit::has(&error, &StorageError::FileNotFound) => return Ok(Vec::new()),
            Err(error) => return Err(error),
            Ok(()) => {}
        }
        match xioutil::read_file(&state.dst_file_path) {
            Ok(bytes) => Ok(bytes),
            Err(error) if os_is_not_exist(&error) => Ok(Vec::new()),
            Err(error) => Err(os_err_to_file_err(Some(error)).unwrap()),
        }
    }

/// loadDstMeta loads the destination's xl.meta and moves the legacy data that has to be preserved (could be slow,
    /// but at max there can be 10,000 parts).
    pub(super) async fn load_dst_meta(&self, ctx: &Ctx, state: &mut RenameState<'_>, format_legacy: bool) -> Result<XlMetaV2> {
        let xl_meta = self.parse_dst_meta_or_legacy(ctx, state, format_legacy)?;
        if format_legacy {
            state.legacy_data_path = path_join(&[&state.dst_volume_dir, &state.mv.dst.path, LEGACY_DATA_DIR]);
            if state.legacy_preserved {
                self.move_legacy_entries(state).await?;
            }
        }
        Ok(xl_meta)
    }

/// parseDstMetaOrLegacy loads the destination's xl.meta and notes in `st` which legacy data has to be preserved.
    pub(super) fn parse_dst_meta_or_legacy(&self, ctx: &Ctx, state: &mut RenameState<'_>, format_legacy: bool) -> Result<XlMetaV2> {
        if !state.dst_buf.is_empty() {
            let (xl_meta, legacy_preserved) = self.parse_dst_meta(ctx, &state.dst_buf, &state.dst_file_path);
            state.legacy_preserved = legacy_preserved;
            return Ok(xl_meta);
        }
        // It is possible that some drives may not have `xl.meta` file
        // in such scenarios verify if at least `part.1` files exist
        // to verify for legacy version.
        if format_legacy {
            // We only need this code if we are moving
            // from `xl.json` to `xl.meta`, we can avoid
            // one extra readdir operation here for all
            // new deployments.
            state.legacy_entries = self.legacy_part_entries(&state.dst_object_dir)?;
            state.legacy_preserved = !state.legacy_entries.is_empty();
        }
        Ok(XlMetaV2::with_settings(self.host.xl_meta_settings()))
    }

/// parseDstMeta parses a non-empty xl.meta of the destination; corrupt content is dropped. The flag tells that
    /// the content was a legacy xl.json whose data has to be preserved.
    pub(super) fn parse_dst_meta(&self, ctx: &Ctx, dst_buf: &[u8], dst_file_path: &str) -> (XlMetaV2, bool) {
        let mut xl_meta = XlMetaV2::with_settings(self.host.xl_meta_settings());
        if is_xl2_v1_format(dst_buf) {
            if xl_meta.load(dst_buf).is_err() {
                // Data appears corrupt. Drop data.
                xl_meta = XlMetaV2::with_settings(self.host.xl_meta_settings());
            }
            return (xl_meta, false);
        }
        // This code-path is to preserve the legacy data.
        let legacy: Result<XlMetaV1Object> = serde_json::from_slice(dst_buf).map_err(Into::into);
        let mut xl_meta_legacy = match legacy {
            Ok(left) => left,
            Err(error) => {
                storage_log_once_if(ctx, Some(&error), &("read-data-unmarshal-".to_string() + dst_file_path), &[]);
                // Data appears corrupt. Drop data.
                return (xl_meta, false);
            }
        };
        xl_meta_legacy.data_dir = LEGACY_DATA_DIR.to_string();
        if let Err(error) = xl_meta.add_legacy(xl_meta_legacy) {
            storage_log_once_if(ctx, Some(&error), &("read-data-add-legacy-".to_string() + dst_file_path), &[]);
        }
        (xl_meta, true)
    }

/// legacyPartEntries lists the entries of an object directory that holds legacy `part.N` files, none otherwise.
    pub(super) fn legacy_part_entries(&self, object_dir: &str) -> Result<Vec<String>> {
        let entries = match read_dir(&*self.host, object_dir) {
            Ok(entries) => entries,
            Err(error) if s3lite_errkit::has(&error, &StorageError::FileNotFound) => Vec::new(),
            Err(error) => return Err(os_err_to_file_err(Some(error)).unwrap()),
        };
        let has_legacy_part = entries.iter().any(|entry| {
            entry != XL_STORAGE_FORMAT_FILE && !entry.ends_with(SLASH_PATH_SEPARATOR) && entry.starts_with("part.")
        });
        Ok(if has_legacy_part { entries } else { Vec::new() })
    }

/// moveLegacyEntries moves the legacy data of the destination into its legacy data dir.
    pub(super) async fn move_legacy_entries(&self, state: &RenameState<'_>) -> Result<()> {
        if state.legacy_entries.is_empty() {
            return Ok(());
        }
        // legacy data dir means its old content, honor system umask.
        if let Err(error) = make_all_directories(&*self.host, &state.legacy_data_path, FileMode(0o777), &state.dst_volume_dir) {
            // any failed mkdir-calls delete them.
            self.rollback_legacy(state).await;
            return Err(os_err_to_file_err(Some(error)).unwrap());
        }
        for entry in state.legacy_entries.iter() {
            // Skip xl.meta renames further, also ignore any directories such as `legacyDataDir`
            if entry == XL_STORAGE_FORMAT_FILE || entry.ends_with(SLASH_PATH_SEPARATOR) {
                continue;
            }

            let from = path_join(&[&state.dst_object_dir, entry]);
            if let Err(error) = rename(&*self.host, &from, &path_join(&[&state.legacy_data_path, entry])) {
                // Any failed rename calls un-roll previous transaction.
                self.rollback_legacy(state).await;

                return Err(os_err_to_file_err(Some(error)).unwrap());
            }
        }
        Ok(())
    }

/// rollbackLegacy un-rolls the preserved legacy data after a failed step.
    pub(super) async fn rollback_legacy(&self, state: &RenameState<'_>) {
        if state.legacy_preserved {
            let _ = self.delete_file(&state.dst_volume_dir, &state.legacy_data_path, true, false).await;
        }
    }
}
