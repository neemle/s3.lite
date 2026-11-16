//! PORT OF go-src/cmd/os-reliable.go (259 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::host::XlStorageHost;
use s3lite_sysio::fsops::oflag;
use crate::domain::kernel::pathx;

// Wrapper functions to os.RemoveAll, which calls reliableRemoveAll
// this is to ensure that if there is a racy parent directory
// create in between we can simply retry the operation.
pub fn removeAll(host: &dyn XlStorageHost, dirPath: &str) -> Result<()> {
    if dirPath == "" {
        return Err(anyhow::Error::new(RequestError::InvalidArgument));
    }

    checkPathLength(dirPath)?;

    if let Err(err) = reliableRemoveAll(host, dirPath) {
        if isSysErrNotDir(&err) {
            // File path cannot be verified since one of
            // the parents is a file.
            return Err(anyhow::Error::new(StorageError::FileAccessDenied));
        } else if isSysErrPathNotFound(&err) {
            // This is a special case should be handled only for
            // windows, because windows API does not return "not a
            // directory" error message. Handle this specifically
            // here.
            return Err(anyhow::Error::new(StorageError::FileAccessDenied));
        }
        return Err(err);
    }
    Ok(())
}

// Reliably retries os.RemoveAll if for some reason os.RemoveAll returns
// syscall.ENOTEMPTY (children has files).
pub fn reliableRemoveAll(host: &dyn XlStorageHost, dirPath: &str) -> Result<()> {
    let mut i = 0;
    let mut err: Result<()>;
    loop {
        // Removes all the directories and files.
        err = RemoveAll(host, dirPath);
        if let Err(e) = &err {
            // Retry only for the first retryable error.
            if isSysErrNotEmpty(e) && i == 0 {
                i += 1;
                continue;
            }
        }
        break;
    }
    err
}

// Wrapper functions to os.MkdirAll, which calls reliableMkdirAll
// this is to ensure that if there is a racy parent directory
// delete in between we can simply retry the operation.
pub fn mkdirAll(host: &dyn XlStorageHost, dirPath: &str, mode: FileMode, baseDir: &str) -> Result<()> {
    if dirPath == "" {
        return Err(anyhow::Error::new(RequestError::InvalidArgument));
    }

    checkPathLength(dirPath)?;

    mkdirAllErr(reliableMkdirAll(host, dirPath, mode, baseDir))
}

// mkdirAllErr converts an error of reliableMkdirAll into the error that
// mkdirAll returns.
pub fn mkdirAllErr(err: Result<()>) -> Result<()> {
    match err {
        Ok(()) => Ok(()),
        Err(err) => {
            if isSysErrNotDir(&err) {
                // File path cannot be verified since one of the parents is a file.
                Err(anyhow::Error::new(StorageError::FileAccessDenied))
            } else if isSysErrPathNotFound(&err) {
                // This is a special case should be handled only for
                // windows, because windows API does not return "not a
                // directory" error message. Handle this specifically here.
                Err(anyhow::Error::new(StorageError::FileAccessDenied))
            } else {
                Err(osErrToFileErr(Some(err)).unwrap())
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
pub fn openFileAll(host: &dyn XlStorageHost, filePath: &str, flags: i32, direct: bool, baseDir: &str) -> Result<std::fs::File> {
    let parentDir = pathx::dir(filePath);
    checkPathLength(&parentDir)?;
    let mut retries = retriesAgainstCleanup(filePath, baseDir);
    loop {
        // Create top level directories if they don't exist.
        // with mode 0777 mkdir honors system umask.
        if let Err(err) = reliableMkdirAll(host, &parentDir, FileMode(0o777), baseDir) {
            if retries > 0 && osIsNotExist(&err) {
                retries -= 1;
                continue;
            }
            return Err(mkdirAllErr(Err(err)).unwrap_err());
        }
        let r: Result<std::fs::File>;
        if direct {
            r = OpenFileDirectIO(host, filePath, flags, FileMode(0o666));
        } else {
            r = OpenFile(host, filePath, flags, FileMode(0o666));
        }
        if let Err(err) = &r {
            if retries > 0 && osIsNotExist(err) && flags & oflag::CREATE != 0 {
                retries -= 1;
                continue;
            }
        }
        return r;
    }
}

// Reliably retries os.MkdirAll if for some reason os.MkdirAll returns
// syscall.ENOENT (parent does not exist).
pub fn reliableMkdirAll(host: &dyn XlStorageHost, dirPath: &str, mode: FileMode, baseDir: &str) -> Result<()> {
    let mut baseDir = baseDir.to_string();
    let mut i = 0;
    let mut err: Result<()>;
    loop {
        // Creates all the parent directories, with mode 0777 mkdir honors system umask.
        err = osMkdirAll(host, dirPath, mode.clone(), &baseDir);
        if let Err(e) = &err {
            // Retry only for the first retryable error.
            if osIsNotExist(e) && i == 0 {
                i += 1;
                // Determine if os.NotExist error is because of
                // baseDir's parent being present, retry it once such
                // that the MkdirAll is retried once for the parent
                // of dirPath.
                // Because it is worth a retry to skip a different
                // baseDir which is slightly higher up the depth.
                let nbaseDir = pathx::dir(&baseDir);
                if baseDir != "" && nbaseDir != "" && nbaseDir != SlashSeparator {
                    baseDir = nbaseDir;
                }
                continue;
            }
        }
        break;
    }
    err
}

// Wrapper function to os.Rename, which calls reliableMkdirAll
// and reliableRenameAll. This is to ensure that if there is a
// racy parent directory delete in between we can simply retry
// the operation.
pub fn renameAll(host: &dyn XlStorageHost, srcFilePath: &str, dstFilePath: &str, baseDir: &str) -> Result<()> {
    if srcFilePath == "" || dstFilePath == "" {
        return Err(anyhow::Error::new(RequestError::InvalidArgument));
    }

    checkPathLength(srcFilePath)?;
    checkPathLength(dstFilePath)?;

    renameAllErr(reliableRename(host, srcFilePath, dstFilePath, baseDir), srcFilePath, dstFilePath)
}

// renameAllErr converts an error of reliableRename into the error that
// renameAll returns.
pub fn renameAllErr(err: Result<()>, srcFilePath: &str, dstFilePath: &str) -> Result<()> {
    match err {
        Ok(()) => Ok(()),
        Err(err) => {
            if isSysErrNotDir(&err) && !osIsNotExist(&err) {
                // Windows can have both isSysErrNotDir(err) and osIsNotExist(err) returning
                // true if the source file path contains an non-existent directory. In that case,
                // we want to return StorageError::FileNotFound instead, which will honored in subsequent
                // switch cases
                Err(anyhow::Error::new(StorageError::FileAccessDenied))
            } else if isSysErrPathNotFound(&err) {
                // This is a special case should be handled only for
                // windows, because windows API does not return "not a
                // directory" error message. Handle this specifically here.
                Err(anyhow::Error::new(StorageError::FileAccessDenied))
            } else if isSysErrCrossDevice(&err) {
                Err(anyhow!("{} ({})->({})", StorageError::CrossDeviceLink, srcFilePath, dstFilePath))
            } else if osIsNotExist(&err) {
                Err(anyhow::Error::new(StorageError::FileNotFound))
            } else if osIsExist(&err) {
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
pub fn retriesAgainstCleanup(filePath: &str, baseDir: &str) -> isize {
    let file = pathx::clean(filePath);
    let rest = file.strip_prefix(pathx::clean(baseDir).as_str()).unwrap_or(&file);
    rest.matches(SlashSeparator).count() as isize
}

// Reliably retries os.Rename if for some reason the directory creation or
// os.Rename returns syscall.ENOENT (parent does not exist) while the source
// is still in place, see retriesAgainstCleanup. The decision uses the error
// of the attempt itself, since another write can recreate the directories
// in between.
pub fn reliableRename(host: &dyn XlStorageHost, srcFilePath: &str, dstFilePath: &str, baseDir: &str) -> Result<()> {
    let mut retries = retriesAgainstCleanup(dstFilePath, baseDir);
    loop {
        let mut err = reliableMkdirAll(host, &pathx::dir(dstFilePath), FileMode(0o777), baseDir);
        if err.is_ok() {
            // After a successful parent directory create attempt a rename.
            err = Rename(host, srcFilePath, dstFilePath);
        }
        match &err {
            Ok(()) => return err,
            Err(e) => {
                if retries == 0 || !osIsNotExist(e) {
                    return err;
                }
            }
        }
        if let Err(serr) = Lstat(host, &pathx::clean(srcFilePath)) {
            // The source is gone: a late call, which the caller cleans up.
            return err;
        }
        retries -= 1;
    }
}
