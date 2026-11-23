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
use crate::cmd::xl_storage::err_error::replace_version_data;

/// addRenamedVersion adds `fi` to the destination's xl.meta, replacing the data of the version it overwrites.
pub(super) fn add_renamed_version(xl_meta: &mut XlMetaV2, file_info: &FileInfo, healing: bool, res: &mut RenameDataResp) -> Result<()> {
    let req_vid = if file_info.version_id == "" { NULL_VERSION_ID.to_string() } else { file_info.version_id.clone() };

    // Empty fi.VersionID indicates that versioning is either
    // suspended or disabled on this bucket. RenameData will replace
    // the 'null' version. We add a free-version to track its tiered
    // content for asynchronous deletion.
    //
    // Note: RestoreObject and HealObject requests don't end up replacing the
    // null version and therefore don't require the free-version to track
    // anything
    if file_info.version_id == "" && !file_info.is_restore_obj_req() && !file_info.healing() {
        // Note: Restore object request reuses PutObject/Multipart
        // upload to copy back its data from the remote tier. This
        // doesn't replace the existing version, so we don't need to add
        // a free-version.
        let _ = xl_meta.add_free_version(file_info.clone());
    }

    replace_version_data(xl_meta, &req_vid, healing, res);
    xl_meta.add_version(file_info.clone())
}

/// renamePartError maps the error of renaming a multipart part into place: a vanished or denied source means the
/// upload ID is gone.
pub(super) fn rename_part_error(err: Error) -> Error {
    if is_sys_err_not_empty(&err) || is_sys_err_not_dir(&err) {
        return StorageError::FileAccessDenied.into();
    }
    let err = os_err_to_file_err(Some(err)).unwrap();
    if s3lite_errkit::has(&err, &StorageError::FileNotFound) || s3lite_errkit::has(&err, &StorageError::FileAccessDenied) {
        return PeerError::UploadIDNotFound.into();
    }
    err
}

// globPaths expands a shell pattern (`*`, `?`, `[...]`); unreadable entries are skipped like filepath.Glob does.
fn glob_paths(pattern: &str) -> Result<Vec<String>> {
    let options = ::glob::MatchOptions { case_sensitive: true, require_literal_separator: true, require_literal_leading_dot: false };
    let paths = ::glob::glob_with(pattern, options).map_err(|error| anyhow!("syntax error in pattern: {error}"))?;
    Ok(paths.flatten().map(|path| path.to_string_lossy().to_string()).collect())
}

// treePaths appends `root` and everything below it (children in lexical order, symlinks are not followed).
fn tree_paths(root: &std::path::Path, out: &mut Vec<String>) {
    out.push(root.to_string_lossy().to_string());
    if root.is_symlink() {
        return;
    }
    // Not a directory (or one that cannot be read): nothing below it.
    let mut names: Vec<_> = std::fs::read_dir(root).into_iter().flatten().flatten().map(|entry| entry.file_name()).collect();
    names.sort();
    for n in names {
        tree_paths(&root.join(n), out);
    }
}

// globStar is filepath.Glob with `**` support (github.com/klauspost/filepathx semantics): the pattern is split at
// every `**`, each part is globbed below the previous matches and a match brings in the whole tree under it.
pub(super) fn glob_star(pattern: &str) -> Result<Vec<String>> {
    if !pattern.contains("**") {
        return glob_paths(pattern);
    }
    let mut matches: Vec<String> = vec![String::new()];
    for part in pattern.split("**") {
        let mut hits: Vec<String> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for pattern in &matches {
            let mut tree = Vec::new();
            for matched in glob_paths(&format!("{pattern}{part}"))? {
                tree_paths(std::path::Path::new(&matched), &mut tree);
            }
            hits.extend(tree.into_iter().filter(|candidate| seen.insert(candidate.clone())));
        }
        matches = hits;
    }
    Ok(matches)
}

/// abandonedBaseDir is the directory of an object below its volume directory, with a trailing slash.
pub(super) fn abandoned_base_dir(volume_dir: &str, path: &str) -> String {
    path_join(&[volume_dir, &(path.to_string() + SLASH_PATH_SEPARATOR)])
}

/// staleInlineEntries lists the inline data entries of `xl` that no data directory in `wantDirs` refers to.
pub(super) fn stale_inline_entries(xl: &XlMetaV2, want_dirs: &[String]) -> Result<Vec<String>> {
    let (keys, lerr) = xl.data.list();
    lerr?;

    // Populate into map, then drop all directories we expect to be there.
    let mut found: HashSet<String> = keys.into_iter().collect();
    for directory in want_dirs {
        found.remove(directory);
    }
    Ok(found.into_iter().collect())
}

/// The storage error of an OS error of a call on a drive: access that is refused is `permission_denied`, a failing
/// drive is faulty, too many open files is told as such. Any other error passes through unchanged.
pub(crate) fn map_os_error(err: Error, permission_denied: StorageError) -> Error {
    if os_is_permission(&err) {
        permission_denied.into()
    } else if is_sys_err_io(&err) {
        StorageError::FaultyDisk.into()
    } else if is_sys_err_too_many_files(&err) {
        StorageError::TooManyOpenFiles.into()
    } else {
        err
    }
}

/// The error of the access check of a volume: a missing volume is told as such, see [`map_os_error`] for the rest.
pub fn convert_access_error(err: Error, permission_denied: StorageError) -> Error {
    if os_is_not_exist(&err) {
        StorageError::VolumeNotFound.into()
    } else {
        map_os_error(err, permission_denied)
    }
}
