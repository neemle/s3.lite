//! PORT OF go-src/cmd/os-reliable.go (259 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::host::XlStorageHost;
use s3lite_sysio::fsops::oflag;
use crate::domain::kernel::pathx;

// Wrapper functions to os.RemoveAll, which calls reliableRemoveAll
// this is to ensure that if there is a racy parent directory
// create in between we can simply retry the operation.
pub fn remove_directory_tree(host: &dyn XlStorageHost, dir_path: &str) -> Result<()> {
    if dir_path == "" {
        return Err(anyhow::Error::new(RequestError::InvalidArgument));
    }

    check_path_length(dir_path)?;

    if let Err(err) = reliable_remove_all(host, dir_path) {
        if is_sys_err_not_dir(&err) {
            // File path cannot be verified since one of
            // the parents is a file.
            return Err(anyhow::Error::new(StorageError::FileAccessDenied));
        } else if is_sys_err_path_not_found(&err) {
            // A path error with ENOENT is reported as access denied here.
            return Err(anyhow::Error::new(StorageError::FileAccessDenied));
        }
        return Err(err);
    }
    Ok(())
}

// Reliably retries os.RemoveAll if for some reason os.RemoveAll returns
// syscall.ENOTEMPTY (children has files).
pub(crate) fn reliable_remove_all(host: &dyn XlStorageHost, dir_path: &str) -> Result<()> {
    let mut i = 0;
    let mut error: Result<()>;
    loop {
        // Removes all the directories and files.
        error = remove_all(host, dir_path);
        if let Err(err) = &error {
            // Retry only for the first retryable error.
            if is_sys_err_not_empty(err) && i == 0 {
                i += 1;
                continue;
            }
        }
        break;
    }
    error
}

// Wrapper functions to os.MkdirAll, which calls reliableMkdirAll
// this is to ensure that if there is a racy parent directory
// delete in between we can simply retry the operation.
pub fn make_all_directories(host: &dyn XlStorageHost, dir_path: &str, mode: FileMode, base_dir: &str) -> Result<()> {
    if dir_path == "" {
        return Err(anyhow::Error::new(RequestError::InvalidArgument));
    }

    check_path_length(dir_path)?;

    mkdir_all_err(reliable_mkdir_all(host, dir_path, mode, base_dir))
}

// mkdirAllErr converts an error of reliableMkdirAll into the error that
// mkdirAll returns.
pub(crate) fn mkdir_all_err(err: Result<()>) -> Result<()> {
    match err {
        Ok(()) => Ok(()),
        Err(err) => {
            if is_sys_err_not_dir(&err) {
                // File path cannot be verified since one of the parents is a file.
                Err(anyhow::Error::new(StorageError::FileAccessDenied))
            } else if is_sys_err_path_not_found(&err) {
                // A path error with ENOENT is reported as access denied here.
                Err(anyhow::Error::new(StorageError::FileAccessDenied))
            } else {
                Err(os_err_to_file_err(Some(err)).unwrap())
            }
        }
    }
}

// openFileAll is mkdirAll for the parent of filePath followed by the open
// of filePath with flags, with direct I/O when direct is set. A cleanup of a
// failed write of the same key can remove the directories in between, see
// retriesAgainstCleanup; then it creates them again. An error of the
// directory creation is the error of mkdirAll, an error of the open is the
// error of the OS call.
pub(crate) fn open_file_all(host: &dyn XlStorageHost, file_path: &str, flags: i32, direct: bool, base_dir: &str) -> Result<std::fs::File> {
    let parent_dir = pathx::dir(file_path);
    check_path_length(&parent_dir)?;
    let mut retries = retries_against_cleanup(file_path, base_dir);
    loop {
        // Create top level directories if they don't exist.
        // with mode 0777 mkdir honors system umask.
        if let Err(error) = reliable_mkdir_all(host, &parent_dir, FileMode(0o777), base_dir) {
            if retries > 0 && os_is_not_exist(&error) {
                retries -= 1;
                continue;
            }
            return Err(mkdir_all_err(Err(error)).unwrap_err());
        }
        let result: Result<std::fs::File>;
        if direct {
            result = open_file_direct_io(host, file_path, flags, FileMode(0o666));
        } else {
            result = open_file(host, file_path, flags, FileMode(0o666));
        }
        if let Err(error) = &result
            && retries > 0 && os_is_not_exist(error) && flags & oflag::CREATE != 0 {
                retries -= 1;
                continue;
            }
        return result;
    }
}

// Reliably retries os.MkdirAll if for some reason os.MkdirAll returns
// syscall.ENOENT (parent does not exist).
pub(crate) fn reliable_mkdir_all(host: &dyn XlStorageHost, dir_path: &str, mode: FileMode, base_dir: &str) -> Result<()> {
    // Creates all the parent directories, with mode 0777 mkdir honors system umask.
    let error = os_mkdir_all(host, dir_path, mode.clone(), base_dir);
    // Retry only for the first retryable error.
    if !matches!(&error, Err(err) if os_is_not_exist(err)) {
        return error;
    }
    // Determine if os.NotExist error is because of
    // baseDir's parent being present, retry it once such
    // that the MkdirAll is retried once for the parent
    // of dirPath.
    // Because it is worth a retry to skip a different
    // baseDir which is slightly higher up the depth.
    let nbase_dir = pathx::dir(base_dir);
    let higher = base_dir != "" && nbase_dir != "" && nbase_dir != SLASH_SEPARATOR;
    let base_dir = if higher { nbase_dir.as_str() } else { base_dir };
    os_mkdir_all(host, dir_path, mode, base_dir)
}

// Wrapper function to os.Rename, which calls reliableMkdirAll
// and reliableRenameAll. This is to ensure that if there is a
// racy parent directory delete in between we can simply retry
// the operation.
pub fn rename_all(host: &dyn XlStorageHost, src_file_path: &str, dst_file_path: &str, base_dir: &str) -> Result<()> {
    if src_file_path == "" || dst_file_path == "" {
        return Err(anyhow::Error::new(RequestError::InvalidArgument));
    }

    check_path_length(src_file_path)?;
    check_path_length(dst_file_path)?;

    rename_all_err(reliable_rename(host, src_file_path, dst_file_path, base_dir), src_file_path, dst_file_path)
}

// renameAllErr converts an error of reliableRename into the error that
// renameAll returns.
pub(crate) fn rename_all_err(err: Result<()>, src_file_path: &str, dst_file_path: &str) -> Result<()> {
    match err {
        Ok(()) => Ok(()),
        Err(err) => {
            if is_sys_err_not_dir(&err) && !os_is_not_exist(&err) {
                // A source path below a file (ENOTDIR) is reported as access denied.
                Err(anyhow::Error::new(StorageError::FileAccessDenied))
            } else if is_sys_err_path_not_found(&err) {
                // A path error with ENOENT is reported as access denied here.
                Err(anyhow::Error::new(StorageError::FileAccessDenied))
            } else if is_sys_err_cross_device(&err) {
                Err(anyhow!("{} ({})->({})", StorageError::CrossDeviceLink, src_file_path, dst_file_path))
            } else if os_is_not_exist(&err) {
                Err(anyhow::Error::new(StorageError::FileNotFound))
            } else if os_is_exist(&err) {
                // This is returned only when destination is a directory and we
                // are attempting a rename from file to directory.
                Err(anyhow::Error::new(StorageError::IsNotRegular))
            } else {
                Err(err)
            }
        }
    }
}

// retriesAgainstCleanup returns how often a write to filePath is retried
// when a directory of its path disappears between the directory creation
// and the use of the directory: once per path level below baseDir.
//
// A failed RenameData, typically one that runs after its caller gave up,
// removes its object directory and the parents that are empty, so it can
// remove the directories that another write of the same key has just
// created. The directory creation or the write then reports "not found"
// although nothing is wrong with the write: retry, which creates the
// directories again. A cleanup removes each directory of the path at most
// once and each failed attempt needs at least one such removal, so one retry
// per path level is enough against any single cleanup.
pub(crate) fn retries_against_cleanup(file_path: &str, base_dir: &str) -> isize {
    let file = pathx::clean(file_path);
    let rest = file.strip_prefix(pathx::clean(base_dir).as_str()).unwrap_or(&file);
    rest.matches(SLASH_SEPARATOR).count() as isize
}

// Reliably retries os.Rename if for some reason the directory creation or
// os.Rename returns syscall.ENOENT (parent does not exist) while the source
// is still in place, see retriesAgainstCleanup. The decision uses the error
// of the attempt itself, since another write can recreate the directories
// in between.
pub(crate) fn reliable_rename(host: &dyn XlStorageHost, src_file_path: &str, dst_file_path: &str, base_dir: &str) -> Result<()> {
    let mut retries = retries_against_cleanup(dst_file_path, base_dir);
    loop {
        let mut error = reliable_mkdir_all(host, &pathx::dir(dst_file_path), FileMode(0o777), base_dir);
        if error.is_ok() {
            // After a successful parent directory create attempt a rename.
            error = rename(host, src_file_path, dst_file_path);
        }
        match &error {
            Ok(()) => return error,
            Err(err) => {
                if retries == 0 || !os_is_not_exist(err) {
                    return error;
                }
            }
        }
        if let Err(_serr) = lstat(host, &pathx::clean(src_file_path)) {
            // The source is gone: a late call, which the caller cleans up.
            return error;
        }
        retries -= 1;
    }
}
