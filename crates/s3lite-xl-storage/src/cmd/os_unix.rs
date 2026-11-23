//! Directory reads and the other plain unix calls of the drive.
#![warn(unused_must_use)]
use anyhow::anyhow;
use crate::cmd::os_instrumented::{fetch_stat, mkdir};
use s3lite_sysio::fsmode::FileMode;
use s3lite_types::cmd::{is_sys_err_path_not_found, is_sys_err_too_many_symlinks, os_is_exist, os_is_not_exist};
use s3lite_types::cmd::storage_errors::{StorageError, os_err_to_file_err};
use s3lite_types::prelude::Result;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use std::ops::ControlFlow;
use std::os::unix::ffi::OsStrExt;
use crate::host::XlStorageHost;

/// Checks that `name` exists (following symlinks), the way access(2) with F_OK does.
pub fn access(name: &str) -> Result<()> {
    std::fs::metadata(name).map(|_| ()).map_err(|error| anyhow::Error::from(error).context(format!("lstat {name}")))
}

// Forked from Golang but chooses to avoid performing lookup
//
// osMkdirAll creates a directory named path,
// along with any necessary parents, and returns nil,
// or else returns an error.
// The permission bits perm (before umask) are used for all
// directories that MkdirAll creates.
// If path is already a directory, MkdirAll does nothing
// and returns nil.
pub(crate) fn os_mkdir_all(host: &dyn XlStorageHost, dir_path: &str, perm: FileMode, base_dir: &str) -> Result<()> {
    if !base_dir.is_empty() && base_dir.starts_with(dir_path) {
        return Ok(());
    }

    // Slow path: make sure parent exists and then call Mkdir for path.
    let trimmed = dir_path.trim_end_matches('/');
    if let Some(parent_end) = trimmed.rfind('/').filter(|position| *position > 0) {
        // Create parent.
        os_mkdir_all(host, &trimmed[..parent_end], perm.clone(), base_dir)?;
    }

    // Parent now exists; invoke Mkdir and use its result.
    match mkdir(host, dir_path, perm) {
        Err(error) if !os_is_exist(&error) => Err(error),
        _ => Ok(()),
    }
}

// The type bits of a directory entry, or None for the entries to be left out. Regular files and directories are
// told by the entry itself; any other kind (symlinks, devices, sockets, pipes, a type the filesystem does not tell)
// takes the type of what the entry stands for, which goes through the stat of the entry.
fn entry_mode(host: &dyn XlStorageHost, entry: &std::fs::DirEntry) -> Result<Option<FileMode>> {
    let file_type = entry.file_type().ok();
    if let Some(file_type) = file_type {
        if file_type.is_file() {
            return Ok(Some(FileMode(0)));
        }
        if file_type.is_dir() {
            return Ok(Some(FileMode::DIR));
        }
    }
    let is_symlink = file_type.is_some_and(|file_type| file_type.is_symlink());
    let target_info = match fetch_stat(host, &entry.path().to_string_lossy()) {
        Ok(target_info) => target_info,
        // It got deleted in the meantime, not found or returns too many symlinks ignore this file/directory.
        Err(error) if os_is_not_exist(&error) || is_sys_err_path_not_found(&error) || is_sys_err_too_many_symlinks(&error) => {
            return Ok(None);
        }
        Err(error) => return Err(error),
    };

    // Ignore symlinked directories.
    if is_symlink && target_info.is_dir() {
        return Ok(None);
    }

    Ok(Some(FileMode(FileMode::from_metadata(&target_info).0 & FileMode::TYPE.0)))
}

// Calls `visit` with the name and the type of every entry of a directory (but not "." and ".."; symlinks to
// directories are left out) until it breaks. The errors are the raw ones of the OS.
fn visit_entries(host: &dyn XlStorageHost, dir_path: &str, mut visit: impl FnMut(&str, FileMode) -> ControlFlow<()>) -> Result<()> {
    for entry in std::fs::read_dir(dir_path)? {
        let entry = entry?;
        let Some(mode) = entry_mode(host, &entry)? else {
            continue;
        };
        if visit(&String::from_utf8_lossy(entry.file_name().as_bytes()), mode).is_break() {
            break;
        }
    }
    Ok(())
}

// readDirFn applies the fn() function on each entries at dirPath, doesn't recurse into
// the directory itself, if the dirPath doesn't exist this function doesn't return
// an error.
pub fn read_dir_fn(host: &dyn XlStorageHost, dir_path: &str, mut apply: impl FnMut(String, FileMode) -> Result<()>) -> Result<()> {
    let visited = visit_entries(host, dir_path, |name, mode| match apply(name.to_string(), mode) {
        // fn() requested to return by caller.
        Err(error) if s3lite_errkit::has(&error, &StorageError::DoneForNow) => ControlFlow::Break(()),
        _ => ControlFlow::Continue(()),
    });
    match visited.map_err(|error| os_err_to_file_err(error).unwrap()) {
        Err(error) if !s3lite_errkit::has(&error, &StorageError::FileNotFound) => Err(error),
        _ => Ok(()),
    }
}

// The listed name of an entry: regular files as they are, directories with a trailing slash, others empty.
fn list_name(name: &str, mode: FileMode) -> String {
    if mode.is_regular() {
        name.to_string()
    } else if mode.is_dir() {
        format!("{name}/")
    } else {
        String::new()
    }
}

// Return the entries at the directory dirPath, up to `limit` of them if there is a limit.
pub(crate) fn list_entries(host: &dyn XlStorageHost, dir_path: &str, limit: Option<usize>) -> Result<Vec<String>> {
    let mut entries: Vec<String> = Vec::new();
    visit_entries(host, dir_path, |name, mode| {
        if limit.is_some_and(|limit| entries.len() >= limit) {
            return ControlFlow::Break(());
        }
        entries.push(list_name(name, mode));
        ControlFlow::Continue(())
    })
    .map_err(|error| os_err_to_file_err(error).unwrap())?;
    Ok(entries)
}

pub(crate) fn global_sync(host: &dyn XlStorageHost) {
    host.os_metrics().measure(OsMetric::Sync, || unsafe {
        libc::sync();
    });
}
