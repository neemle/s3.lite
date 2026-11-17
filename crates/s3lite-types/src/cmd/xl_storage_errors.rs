//! PORT OF go-src/cmd/xl-storage-errors.go (141 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// errors.Is(err, syscall.Errno) / errors.As(err, &pathErr) helpers (Go stdlib semantics)
fn errnoIs(err: &anyhow::Error, errno: i32) -> bool {
    err.chain().any(|e| match s3lite_errkit::find::<_, std::io::Error>(&e) {
        Some(ioe) => ioe.raw_os_error() == Some(errno),
        None => false,
    })
}

fn asPathErr(err: &anyhow::Error) -> Option<&std::io::Error> {
    // errors.As(err, &pathErr) with a *os.PathError: an os.LinkError (rename/link/symlink) is a distinct type
    // and never matches, even though it wraps an errno.
    if isLinkError(err) {
        return None;
    }
    err.chain().find_map(|e| e.downcast_ref::<std::io::Error>())
}

/// No space left on device error
pub fn isSysErrNoSpace(err: &anyhow::Error) -> bool {
    errnoIs(err, libc::ENOSPC)
}

/// Invalid argument, unsupported flags such as O_DIRECT
pub fn isSysErrInvalidArg(err: &anyhow::Error) -> bool {
    errnoIs(err, libc::EINVAL)
}

/// Input/output error
pub fn isSysErrIO(err: &anyhow::Error) -> bool {
    errnoIs(err, libc::EIO)
}

/// Check if the given error corresponds to EISDIR (is a directory).
pub fn isSysErrIsDir(err: &anyhow::Error) -> bool {
    errnoIs(err, libc::EISDIR)
}

/// Check if the given error corresponds to ENOTDIR (is not a directory).
pub fn isSysErrNotDir(err: &anyhow::Error) -> bool {
    errnoIs(err, libc::ENOTDIR)
}

/// Check if the given error corresponds to the ENAMETOOLONG (name too long).
pub fn isSysErrTooLong(err: &anyhow::Error) -> bool {
    errnoIs(err, libc::ENAMETOOLONG)
}

/// Check if the given error corresponds to the ELOOP (too many symlinks).
pub fn isSysErrTooManySymlinks(err: &anyhow::Error) -> bool {
    errnoIs(err, libc::ELOOP)
}

/// Check if the given error corresponds to ENOTEMPTY (directory not empty).
pub fn isSysErrNotEmpty(err: &anyhow::Error) -> bool {
    errnoIs(err, libc::ENOTEMPTY)
}

/// Check if the given error is a path error carrying ENOENT.
pub fn isSysErrPathNotFound(err: &anyhow::Error) -> bool {
    asPathErr(err).is_some_and(|pathErr| pathErr.raw_os_error() == Some(libc::ENOENT))
}

pub fn isSysErrCrossDevice(err: &anyhow::Error) -> bool {
    errnoIs(err, libc::EXDEV)
}

/// Check if given error corresponds to too many open files
pub fn isSysErrTooManyFiles(err: &anyhow::Error) -> bool {
    errnoIs(err, libc::ENFILE) || errnoIs(err, libc::EMFILE)
}

pub fn osIsNotExist(err: &anyhow::Error) -> bool {
    err.chain().any(|e| match s3lite_errkit::find::<_, std::io::Error>(&e) {
        Some(ioe) => ioe.kind() == std::io::ErrorKind::NotFound,
        None => false,
    })
}

pub fn osIsPermission(err: &anyhow::Error) -> bool {
    err.chain().any(|e| match s3lite_errkit::find::<_, std::io::Error>(&e) {
        Some(ioe) => ioe.kind() == std::io::ErrorKind::PermissionDenied,
        None => false,
    }) || errnoIs(err, libc::EROFS)
}

pub fn osIsExist(err: &anyhow::Error) -> bool {
    err.chain().any(|e| match s3lite_errkit::find::<_, std::io::Error>(&e) {
        Some(ioe) => ioe.kind() == std::io::ErrorKind::AlreadyExists,
        None => false,
    })
}
