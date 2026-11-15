//! PORT OF go-src/cmd/os_windows.go (201 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::vendor::errors; // Go stdlib errors: Is
use crate::vendor::os;
use crate::domain::kernel::pathx;
use crate::vendor::syscall;

pub fn access(name: &str) -> Result<()> {
    os::Lstat(name)?;
    Ok(())
}

pub fn osMkdirAll(dirPath: &str, perm: FileMode, _: &str) -> Result<()> {
    // baseDir is not honored in windows platform
    s3lite_sysio::fsops::mkdir_all(dirPath, perm.0).map_err(Into::into)
}

// readDirFn applies the fn() function on each entries at dirPath, doesn't recurse into
// the directory itself, if the dirPath doesn't exist this function doesn't return
// an error.
pub fn readDirFn(dirPath: &str, mut filter: impl FnMut(String, FileMode) -> Result<()>) -> Result<()> {
    // Ensure we don't pick up files as directories.
    let mut globAll = pathx::clean_os(dirPath) + "\\*";
    // Go's os package rewrites long paths (fixLongPath), but syscall.FindFirstFile does not: past MAX_PATH
    // it fails with file-not-found. Use the extended-length prefix for long absolute drive paths.
    if globAll.len() >= 248 && !globAll.starts_with("\\\\") && globAll.as_bytes().get(1) == Some(&b':') {
        globAll = format!("\\\\?\\{}", globAll);
    }
    let globAllP = match syscall::UTF16PtrFromString(&globAll) {
        Ok(p) => p,
        Err(_) => return Err(anyhow::Error::new(RequestError::InvalidArgument)),
    };
    let mut data = syscall::Win32finddata::default();
    let handle = match syscall::FindFirstFile(globAllP, &mut data) {
        Ok(h) => h,
        Err(err) => {
            let err = syscallErrToFileErr(dirPath, Some(err)).unwrap();
            if s3lite_errkit::has(&err, &StorageError::FileNotFound) {
                return Ok(());
            }
            return Err(err);
        }
    };
    let _closeHandle = scopeguard::guard(handle, |h| {
        syscall::FindClose(h);
    });

    let mut err: Option<Error> = None;
    loop {
        if let Some(e) = err.take() {
            if errors::Is(&e, &syscall::ERROR_NO_MORE_FILES) {
                break;
            }
            if isSysErrPathNotFound(&e) {
                return Ok(());
            }
            let e = osErrToFileErr(anyhow::Error::from(os::PathError {
                Op: "FindNextFile".to_string(),
                Path: dirPath.to_string(),
                Err: e,
            })).unwrap();
            if s3lite_errkit::has(&e, &StorageError::FileNotFound) {
                return Ok(());
            }
            return Err(e);
        }
        let name = syscall::UTF16ToString(&data.FileName[0..]);
        if name == "" || name == "." || name == ".." {
            // Useless names
            err = syscall::FindNextFile(handle, &mut data).err();
            continue;
        }

        let mut typ: FileMode = FileMode(0); // regular file
        if data.FileAttributes & syscall::FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            // Reparse point is a symlink
            let fi = match os::Stat(&pathJoin(&[dirPath, &name])) {
                Ok(fi) => fi,
                Err(e) => {
                    // It got deleted in the meantime, not found
                    // or returns too many symlinks ignore this
                    // file/directory.
                    if osIsNotExist(&e) || isSysErrPathNotFound(&e) || isSysErrTooManySymlinks(&e) {
                        err = syscall::FindNextFile(handle, &mut data).err();
                        continue;
                    }
                    return Err(e);
                }
            };

            if fi.IsDir() {
                // Ignore symlinked directories.
                err = syscall::FindNextFile(handle, &mut data).err();
                continue;
            }

            typ = fi.Mode();
        } else if data.FileAttributes & syscall::FILE_ATTRIBUTE_DIRECTORY != 0 {
            typ = FileMode::DIR;
        }

        if let Err(e) = filter(name, typ) {
            if s3lite_errkit::has(&e, &StorageError::DoneForNow) {
                // filtering requested to return by caller.
                return Ok(());
            }
        }
        err = syscall::FindNextFile(handle, &mut data).err();
    }

    Ok(())
}

// Return N entries at the directory dirPath.
pub fn readDirWithOpts(dirPath: &str, opts: readDirOpts) -> Result<Vec<String>> {
    let mut entries: Vec<String> = Vec::new();
    // Ensure we don't pick up files as directories.
    let mut globAll = pathx::clean_os(dirPath) + "\\*";
    // Go's os package rewrites long paths (fixLongPath), but syscall.FindFirstFile does not: past MAX_PATH
    // it fails with file-not-found. Use the extended-length prefix for long absolute drive paths.
    if globAll.len() >= 248 && !globAll.starts_with("\\\\") && globAll.as_bytes().get(1) == Some(&b':') {
        globAll = format!("\\\\?\\{}", globAll);
    }
    let globAllP = match syscall::UTF16PtrFromString(&globAll) {
        Ok(p) => p,
        Err(_) => return Err(anyhow::Error::new(RequestError::InvalidArgument)),
    };
    let mut data = syscall::Win32finddata::default();
    let handle = match syscall::FindFirstFile(globAllP, &mut data) {
        Ok(h) => h,
        Err(err) => {
            return Err(syscallErrToFileErr(dirPath, Some(err)).unwrap());
        }
    };

    let _closeHandle = scopeguard::guard(handle, |h| {
        syscall::FindClose(h);
    });

    let mut count = opts.count;
    let mut err: Option<Error> = None;
    while count != 0 {
        if let Some(e) = err.take() {
            if errors::Is(&e, &syscall::ERROR_NO_MORE_FILES) {
                break;
            }
            return Err(osErrToFileErr(anyhow::Error::from(os::PathError {
                Op: "FindNextFile".to_string(),
                Path: dirPath.to_string(),
                Err: e,
            })).unwrap());
        }

        let mut name = syscall::UTF16ToString(&data.FileName[0..]);
        if name == "" || name == "." || name == ".." {
            // Useless names
            err = syscall::FindNextFile(handle, &mut data).err();
            continue;
        }

        if data.FileAttributes & syscall::FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            // Reparse point is a symlink
            let fi = match os::Stat(&pathJoin(&[dirPath, &name])) {
                Ok(fi) => fi,
                Err(e) => {
                    // It got deleted in the meantime, not found
                    // or returns too many symlinks ignore this
                    // file/directory.
                    if osIsNotExist(&e) || isSysErrPathNotFound(&e) || isSysErrTooManySymlinks(&e) {
                        err = syscall::FindNextFile(handle, &mut data).err();
                        continue;
                    }
                    return Err(e);
                }
            };

            if !opts.followDirSymlink && fi.IsDir() {
                // directory symlinks are ignored.
                err = syscall::FindNextFile(handle, &mut data).err();
                continue;
            }
        } else if data.FileAttributes & syscall::FILE_ATTRIBUTE_DIRECTORY != 0 {
            name += SlashSeparator;
        }

        count -= 1;
        entries.push(name);
        err = syscall::FindNextFile(handle, &mut data).err();
    }

    Ok(entries)
}

pub fn globalSync() {
    // no-op on windows
}

pub fn syscallErrToFileErr(dirPath: &str, err: Option<Error>) -> Option<Error> {
    match err {
        None => None,
        Some(err) => {
            if errors::Is(&err, &syscall::ERROR_FILE_NOT_FOUND) {
                Some(anyhow::Error::new(StorageError::FileNotFound))
            } else if errors::Is(&err, &syscall::ERROR_ACCESS_DENIED) {
                Some(anyhow::Error::new(StorageError::FileAccessDenied))
            } else {
                // Fails on file not found and when not a directory.
                osErrToFileErr(anyhow::Error::from(os::PathError {
                    Op: "FindNextFile".to_string(),
                    Path: dirPath.to_string(),
                    Err: err,
                }))
            }
        }
    }
}
