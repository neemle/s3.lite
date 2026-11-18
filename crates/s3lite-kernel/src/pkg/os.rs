//! pkg shim `os` (owner: G5) -- pkg/os
#![warn(unused_must_use)]
use crate::prelude::*;

fn io_kind(err: &Error) -> Option<std::io::ErrorKind> {
    for cause in err.chain() {
        if let Some(e) = s3lite_errkit::find::<_, std::io::Error>(&cause) {
            return Some(e.kind());
        }
    }
    None
}

/// IsNotExist reports whether the error is known to report that a file or directory does not exist.
pub fn is_not_exist(err: &Error) -> bool {
    if io_kind(err) == Some(std::io::ErrorKind::NotFound) {
        return true;
    }
    let s = err.to_string();
    s.contains("no such file or directory") || s.contains("file does not exist") || s.contains("The system cannot find the")
}

/// IsExist reports whether the error is known to report that a file or directory already exists.
pub fn is_exist(err: &Error) -> bool {
    if io_kind(err) == Some(std::io::ErrorKind::AlreadyExists) {
        return true;
    }
    let s = err.to_string();
    s.contains("file exists") || s.contains("file already exists") || s.contains("directory not empty")
}

/// IsPermission reports whether the error is known to report that permission is denied.
pub fn is_permission(err: &Error) -> bool {
    io_kind(err) == Some(std::io::ErrorKind::PermissionDenied) || err.to_string().contains("permission denied")
}

/// IsTimeout reports whether the error is a timeout.
pub fn is_timeout(err: &Error) -> bool {
    io_kind(err) == Some(std::io::ErrorKind::TimedOut)
}

/// ErrNotExist - sentinel
pub fn err_not_exist() -> Error {
    std::io::Error::new(std::io::ErrorKind::NotFound, "file does not exist").into()
}
