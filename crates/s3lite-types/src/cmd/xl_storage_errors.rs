//! PORT OF go-src/cmd/xl-storage-errors.go (141 lines)
#![warn(unused_must_use)]
use anyhow::anyhow;
use crate::reloc::misc::is_link_error;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;

// errors.Is(err, syscall.Errno) / errors.As(err, &pathErr) helpers (Go stdlib semantics)
fn errno_is(err: &anyhow::Error, errno: i32) -> bool {
    err.chain()
        .any(|error| s3lite_errkit::find::<_, std::io::Error>(&error).is_some_and(|ioe| ioe.raw_os_error() == Some(errno)))
}

fn as_path_err(err: &anyhow::Error) -> Option<&std::io::Error> {
    // errors.As(err, &pathErr) with a *os.PathError: an os.LinkError (rename/link/symlink) is a distinct type
    // and never matches, even though it wraps an errno.
    if is_link_error(err) {
        return None;
    }
    s3lite_errkit::find::<_, std::io::Error>(err)
}

/// No space left on device error
pub fn is_sys_err_no_space(err: &anyhow::Error) -> bool {
    errno_is(err, libc::ENOSPC)
}

/// Invalid argument, unsupported flags such as O_DIRECT
pub fn is_sys_err_invalid_arg(err: &anyhow::Error) -> bool {
    errno_is(err, libc::EINVAL)
}

/// Input/output error
pub fn is_sys_err_io(err: &anyhow::Error) -> bool {
    errno_is(err, libc::EIO)
}

/// Check if the given error corresponds to EISDIR (is a directory).
pub fn is_sys_err_is_dir(err: &anyhow::Error) -> bool {
    errno_is(err, libc::EISDIR)
}

/// Check if the given error corresponds to ENOTDIR (is not a directory).
pub fn is_sys_err_not_dir(err: &anyhow::Error) -> bool {
    errno_is(err, libc::ENOTDIR)
}

/// Check if the given error corresponds to the ENAMETOOLONG (name too long).
pub fn is_sys_err_too_long(err: &anyhow::Error) -> bool {
    errno_is(err, libc::ENAMETOOLONG)
}

/// Check if the given error corresponds to the ELOOP (too many symlinks).
pub fn is_sys_err_too_many_symlinks(err: &anyhow::Error) -> bool {
    errno_is(err, libc::ELOOP)
}

/// Check if the given error corresponds to ENOTEMPTY (directory not empty).
pub fn is_sys_err_not_empty(err: &anyhow::Error) -> bool {
    errno_is(err, libc::ENOTEMPTY)
}

/// Check if the given error is a path error carrying ENOENT.
pub fn is_sys_err_path_not_found(err: &anyhow::Error) -> bool {
    as_path_err(err).is_some_and(|path_err| path_err.raw_os_error() == Some(libc::ENOENT))
}

pub fn is_sys_err_cross_device(err: &anyhow::Error) -> bool {
    errno_is(err, libc::EXDEV)
}

/// Check if given error corresponds to too many open files
pub fn is_sys_err_too_many_files(err: &anyhow::Error) -> bool {
    errno_is(err, libc::ENFILE) || errno_is(err, libc::EMFILE)
}

pub fn os_is_not_exist(err: &anyhow::Error) -> bool {
    err.chain().any(|error| {
        s3lite_errkit::find::<_, std::io::Error>(&error).is_some_and(|ioe| ioe.kind() == std::io::ErrorKind::NotFound)
    })
}

pub fn os_is_permission(err: &anyhow::Error) -> bool {
    err.chain().any(|error| {
        s3lite_errkit::find::<_, std::io::Error>(&error)
            .is_some_and(|ioe| ioe.kind() == std::io::ErrorKind::PermissionDenied)
    }) || errno_is(err, libc::EROFS)
}

pub fn os_is_exist(err: &anyhow::Error) -> bool {
    err.chain().any(|error| {
        s3lite_errkit::find::<_, std::io::Error>(&error).is_some_and(|ioe| ioe.kind() == std::io::ErrorKind::AlreadyExists)
    })
}
