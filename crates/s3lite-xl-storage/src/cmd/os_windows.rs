//! PORT OF go-src/cmd/os_windows.go (201 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::host::XlStorageHost;
use crate::vendor::errors; // Go stdlib errors: Is
use crate::domain::kernel::pathx;
use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_FILE_NOT_FOUND, ERROR_NO_MORE_FILES};
use windows_sys::Win32::Storage::FileSystem::{FindClose, FindFirstFileW, FindNextFileW, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, WIN32_FIND_DATAW};

// A NUL-terminated UTF-16 string for the Win32 API.
fn utf16Nul(s: &str) -> Result<Vec<u16>> {
    if s.contains('\0') {
        return Err(anyhow::Error::new(RequestError::InvalidArgument));
    }
    Ok(s.encode_utf16().chain(std::iter::once(0)).collect())
}

// The text of a NUL-terminated UTF-16 buffer.
fn utf16ToString(s: &[u16]) -> String {
    let end = s.iter().position(|&c| c == 0).unwrap_or(s.len());
    String::from_utf16_lossy(&s[..end])
}

fn findFirst(name: &[u16], data: &mut WIN32_FIND_DATAW) -> Result<isize> {
    let h = unsafe { FindFirstFileW(name.as_ptr(), data) } as isize;
    if h == -1 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(h)
}

fn findNext(h: isize, data: &mut WIN32_FIND_DATAW) -> Result<()> {
    if unsafe { FindNextFileW(h as _, data) } == 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(())
}

fn findClose(h: isize) {
    unsafe { FindClose(h as _) };
}

pub fn access(host: &dyn XlStorageHost, name: &str) -> Result<()> {
    Lstat(host, name)?;
    Ok(())
}

pub fn osMkdirAll(host: &dyn XlStorageHost, dirPath: &str, perm: FileMode, _: &str) -> Result<()> {
    // baseDir is not honored in windows platform
    s3lite_sysio::fsops::mkdir_all(dirPath, perm.0).map_err(Into::into)
}

// readDirFn applies the fn() function on each entries at dirPath, doesn't recurse into
// the directory itself, if the dirPath doesn't exist this function doesn't return
// an error.
pub fn readDirFn(host: &dyn XlStorageHost, dirPath: &str, mut filter: impl FnMut(String, FileMode) -> Result<()>) -> Result<()> {
    // Ensure we don't pick up files as directories.
    let mut globAll = pathx::clean_os(dirPath) + "\\*";
    // Go's os package rewrites long paths (fixLongPath), but syscall.FindFirstFile does not: past MAX_PATH
    // it fails with file-not-found. Use the extended-length prefix for long absolute drive paths.
    if globAll.len() >= 248 && !globAll.starts_with("\\\\") && globAll.as_bytes().get(1) == Some(&b':') {
        globAll = format!("\\\\?\\{}", globAll);
    }
    let globAllP = match utf16Nul(&globAll) {
        Ok(p) => p,
        Err(_) => return Err(anyhow::Error::new(RequestError::InvalidArgument)),
    };
    let mut data = unsafe { std::mem::zeroed::<WIN32_FIND_DATAW>() };
    let handle = match findFirst(&globAllP, &mut data) {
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
        findClose(h);
    });

    let mut err: Option<Error> = None;
    loop {
        if let Some(e) = err.take() {
            if s3lite_errkit::has_os_error(&e, ERROR_NO_MORE_FILES as i32) {
                break;
            }
            if isSysErrPathNotFound(&e) {
                return Ok(());
            }
            let e = osErrToFileErr(e.context(format!("FindNextFile {dirPath}"))).unwrap();
            if s3lite_errkit::has(&e, &StorageError::FileNotFound) {
                return Ok(());
            }
            return Err(e);
        }
        let name = utf16ToString(&data.cFileName);
        if name == "" || name == "." || name == ".." {
            // Useless names
            err = findNext(handle, &mut data).err();
            continue;
        }

        let mut typ: FileMode = FileMode(0); // regular file
        if data.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            // Reparse point is a symlink
            let fi = match Stat(host, &pathJoin(&[dirPath, &name])) {
                Ok(fi) => fi,
                Err(e) => {
                    // It got deleted in the meantime, not found
                    // or returns too many symlinks ignore this
                    // file/directory.
                    if osIsNotExist(&e) || isSysErrPathNotFound(&e) || isSysErrTooManySymlinks(&e) {
                        err = findNext(handle, &mut data).err();
                        continue;
                    }
                    return Err(e);
                }
            };

            if fi.is_dir() {
                // Ignore symlinked directories.
                err = findNext(handle, &mut data).err();
                continue;
            }

            typ = FileMode::from_metadata(&fi);
        } else if data.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0 {
            typ = FileMode::DIR;
        }

        if let Err(e) = filter(name, typ) {
            if s3lite_errkit::has(&e, &StorageError::DoneForNow) {
                // filtering requested to return by caller.
                return Ok(());
            }
        }
        err = findNext(handle, &mut data).err();
    }

    Ok(())
}

// Return N entries at the directory dirPath.
pub fn readDirWithOpts(host: &dyn XlStorageHost, dirPath: &str, opts: readDirOpts) -> Result<Vec<String>> {
    let mut entries: Vec<String> = Vec::new();
    // Ensure we don't pick up files as directories.
    let mut globAll = pathx::clean_os(dirPath) + "\\*";
    // Go's os package rewrites long paths (fixLongPath), but syscall.FindFirstFile does not: past MAX_PATH
    // it fails with file-not-found. Use the extended-length prefix for long absolute drive paths.
    if globAll.len() >= 248 && !globAll.starts_with("\\\\") && globAll.as_bytes().get(1) == Some(&b':') {
        globAll = format!("\\\\?\\{}", globAll);
    }
    let globAllP = match utf16Nul(&globAll) {
        Ok(p) => p,
        Err(_) => return Err(anyhow::Error::new(RequestError::InvalidArgument)),
    };
    let mut data = unsafe { std::mem::zeroed::<WIN32_FIND_DATAW>() };
    let handle = match findFirst(&globAllP, &mut data) {
        Ok(h) => h,
        Err(err) => {
            return Err(syscallErrToFileErr(dirPath, Some(err)).unwrap());
        }
    };

    let _closeHandle = scopeguard::guard(handle, |h| {
        findClose(h);
    });

    let mut count = opts.count;
    let mut err: Option<Error> = None;
    while count != 0 {
        if let Some(e) = err.take() {
            if s3lite_errkit::has_os_error(&e, ERROR_NO_MORE_FILES as i32) {
                break;
            }
            return Err(osErrToFileErr(e.context(format!("FindNextFile {dirPath}"))).unwrap());
        }

        let mut name = utf16ToString(&data.cFileName);
        if name == "" || name == "." || name == ".." {
            // Useless names
            err = findNext(handle, &mut data).err();
            continue;
        }

        if data.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            // Reparse point is a symlink
            let fi = match Stat(host, &pathJoin(&[dirPath, &name])) {
                Ok(fi) => fi,
                Err(e) => {
                    // It got deleted in the meantime, not found
                    // or returns too many symlinks ignore this
                    // file/directory.
                    if osIsNotExist(&e) || isSysErrPathNotFound(&e) || isSysErrTooManySymlinks(&e) {
                        err = findNext(handle, &mut data).err();
                        continue;
                    }
                    return Err(e);
                }
            };

            if !opts.followDirSymlink && fi.is_dir() {
                // directory symlinks are ignored.
                err = findNext(handle, &mut data).err();
                continue;
            }
        } else if data.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0 {
            name += SlashSeparator;
        }

        count -= 1;
        entries.push(name);
        err = findNext(handle, &mut data).err();
    }

    Ok(entries)
}

pub fn globalSync(host: &dyn XlStorageHost) {
    // no-op on windows
}

pub fn syscallErrToFileErr(dirPath: &str, err: Option<Error>) -> Option<Error> {
    match err {
        None => None,
        Some(err) => {
            if s3lite_errkit::has_os_error(&err, ERROR_FILE_NOT_FOUND as i32) {
                Some(anyhow::Error::new(StorageError::FileNotFound))
            } else if s3lite_errkit::has_os_error(&err, ERROR_ACCESS_DENIED as i32) {
                Some(anyhow::Error::new(StorageError::FileAccessDenied))
            } else {
                // Fails on file not found and when not a directory.
                osErrToFileErr(err.context(format!("FindNextFile {dirPath}")))
            }
        }
    }
}
