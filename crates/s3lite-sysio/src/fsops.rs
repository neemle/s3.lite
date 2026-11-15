//! Small file system operations whose exact semantics the disk layout relies on, written over `std::fs`.
//!
//! `std` has the primitives but not these contracts, so they are named here instead of being re-derived at every call
//! site:
//!
//! * [`remove`] deletes a file *or* an empty directory (`std` needs two calls and picks the wrong error);
//! * [`remove_all`] treats a missing path as success and never follows a symlink out of the tree;
//! * [`mkdir`] / [`mkdir_all`] apply the permission bits at creation time (before the umask) and `mkdir_all`
//!   tolerates losing a creation race against another process;
//! * [`rename`] is `std::fs::rename` (POSIX `rename(2)`: atomic replace within a file system).
//!
//! Every function returns the raw `io::Error`, so callers classify failures with `ErrorKind` or `raw_os_error`.

use std::fs;
use std::io;
use std::path::Path;

/// Permission bits used by directories created implicitly on the way to a file.
pub const DEFAULT_DIR_MODE: u32 = 0o777;

fn dir_builder(recursive: bool, mode: u32) -> fs::DirBuilder {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(recursive);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(mode & 0o7777);
    }
    #[cfg(not(unix))]
    let _ = mode;
    builder
}

fn is_not_a_directory(err: &io::Error) -> bool {
    #[cfg(unix)]
    {
        err.raw_os_error() == Some(libc::ENOTDIR)
    }
    #[cfg(not(unix))]
    {
        err.kind() == io::ErrorKind::NotADirectory
    }
}

/// Creates one directory with the permission bits `mode` (the umask still applies).
pub fn mkdir(path: impl AsRef<Path>, mode: u32) -> io::Result<()> {
    dir_builder(false, mode).create(path)
}

/// Creates `path` and every missing parent; succeeds when `path` already is a directory (also when another process
/// created it first) and fails with `ENOTDIR` when it is a file.
pub fn mkdir_all(path: impl AsRef<Path>, mode: u32) -> io::Result<()> {
    let path = path.as_ref();
    if let Ok(meta) = fs::metadata(path) {
        return if meta.is_dir() { Ok(()) } else { Err(not_a_directory()) };
    }
    match dir_builder(true, mode).create(path) {
        Err(err) if err.kind() == io::ErrorKind::AlreadyExists && path.is_dir() => Ok(()),
        other => other,
    }
}

fn not_a_directory() -> io::Error {
    #[cfg(unix)]
    {
        io::Error::from_raw_os_error(libc::ENOTDIR)
    }
    #[cfg(not(unix))]
    {
        io::Error::new(io::ErrorKind::NotADirectory, "not a directory")
    }
}

/// Removes a file, a symlink or an empty directory. When both attempts fail the error of the directory removal is
/// reported, unless the path is not a directory at all (then the file removal error is the meaningful one).
pub fn remove(path: impl AsRef<Path>) -> io::Result<()> {
    let path = path.as_ref();
    let file_err = match fs::remove_file(path) {
        Ok(()) => return Ok(()),
        Err(err) => err,
    };
    match fs::remove_dir(path) {
        Ok(()) => Ok(()),
        Err(dir_err) if is_not_a_directory(&dir_err) => Err(file_err),
        Err(dir_err) => Err(dir_err),
    }
}

/// Removes `path` and everything below it; a missing path (and the empty path) is success. A symlink is removed, not
/// followed.
pub fn remove_all(path: impl AsRef<Path>) -> io::Result<()> {
    let path = path.as_ref();
    if path.as_os_str().is_empty() {
        return Ok(());
    }
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(err),
    };
    let removed = if meta.is_dir() { fs::remove_dir_all(path) } else { fs::remove_file(path) };
    match removed {
        Err(err) if err.kind() != io::ErrorKind::NotFound => Err(err),
        _ => Ok(()),
    }
}

/// Moves `from` to `to`, replacing an existing `to` atomically (same file system).
pub fn rename(from: impl AsRef<Path>, to: impl AsRef<Path>) -> io::Result<()> {
    fs::rename(from, to)
}
