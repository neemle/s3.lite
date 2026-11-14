//! silo-pkg shim `os` (owner: G5) -- github.com/pgsty/silo-pkg/v3/os
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;

fn ioKind(err: &Error) -> Option<std::io::ErrorKind> {
    for cause in err.chain() {
        if let Some(e) = cause.downcast_ref::<std::io::Error>() {
            return Some(e.kind());
        }
    }
    None
}

/// IsNotExist reports whether the error is known to report that a file or directory does not exist.
pub fn IsNotExist(err: &Error) -> bool {
    if ioKind(err) == Some(std::io::ErrorKind::NotFound) {
        return true;
    }
    let s = err.to_string();
    s.contains("no such file or directory") || s.contains("file does not exist") || s.contains("The system cannot find the")
}

/// IsExist reports whether the error is known to report that a file or directory already exists.
pub fn IsExist(err: &Error) -> bool {
    if ioKind(err) == Some(std::io::ErrorKind::AlreadyExists) {
        return true;
    }
    let s = err.to_string();
    s.contains("file exists") || s.contains("file already exists") || s.contains("directory not empty")
}

/// IsPermission reports whether the error is known to report that permission is denied.
pub fn IsPermission(err: &Error) -> bool {
    ioKind(err) == Some(std::io::ErrorKind::PermissionDenied) || err.to_string().contains("permission denied")
}

/// IsTimeout reports whether the error is a timeout.
pub fn IsTimeout(err: &Error) -> bool {
    ioKind(err) == Some(std::io::ErrorKind::TimedOut)
}

/// ErrNotExist - sentinel
pub fn ErrNotExist() -> Error {
    std::io::Error::new(std::io::ErrorKind::NotFound, "file does not exist").into()
}
