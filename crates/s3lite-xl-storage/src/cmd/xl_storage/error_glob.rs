use s3lite_kernel::domain::kernel::objnames::SLASH_PATH_SEPARATOR;
use s3lite_types::cmd::{
    FileInfo, RenameDataResp, XlMetaV2, is_sys_err_io, meta_data_pool_get, is_sys_err_not_dir, is_sys_err_not_empty, is_sys_err_too_many_files, os_is_not_exist, os_is_permission,
};
use s3lite_types::cmd::storage_errors::{StorageError, os_err_to_file_err};
use s3lite_types::domain::types::typed_errors::PeerError;
use crate::prelude::{Error, Result};
use s3lite_types::reloc::xl_consts::NULL_VERSION_ID;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use anyhow::anyhow;
use std::collections::HashSet;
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
pub(crate) fn rename_part_error(err: Error) -> Error {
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

/// The bytes of an xl.meta file for `xl`. Marshaling fails only for an inline-data section that is not valid, and a
/// metadata this crate holds never carries one: every loader of an `XlMetaV2` repairs a section that fails validation
/// (`is_indexed_meta_v2` for the indexed layout, `read_legacy_meta` for the older ones) and every writer of the section
/// (`replace`, `remove`, `serialize`) builds a valid one, so the error of `append_to` cannot happen here.
pub(super) fn marshal_xl_meta(xl: &XlMetaV2) -> Vec<u8> {
    xl.append_to(meta_data_pool_get()).expect("the inline data of a loaded or built xl.meta is valid")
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
