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

/// Flag bits of [`open_file`]: the libc values on unix, the Linux numbering elsewhere.
pub mod oflag {
    #[cfg(unix)]
    mod bits {
        pub const RDONLY: i32 = libc::O_RDONLY;
        pub const WRONLY: i32 = libc::O_WRONLY;
        pub const RDWR: i32 = libc::O_RDWR;
        pub const APPEND: i32 = libc::O_APPEND;
        pub const CREATE: i32 = libc::O_CREAT;
        pub const EXCL: i32 = libc::O_EXCL;
        pub const SYNC: i32 = libc::O_SYNC;
        pub const TRUNC: i32 = libc::O_TRUNC;
    }
    #[cfg(not(unix))]
    mod bits {
        pub const RDONLY: i32 = 0x0;
        pub const WRONLY: i32 = 0x1;
        pub const RDWR: i32 = 0x2;
        pub const APPEND: i32 = 0x400;
        pub const CREATE: i32 = 0x40;
        pub const EXCL: i32 = 0x80;
        pub const SYNC: i32 = 0x101000;
        pub const TRUNC: i32 = 0x200;
    }
    pub use bits::*;
}

fn access_options(flags: i32) -> fs::OpenOptions {
    let mut opts = fs::OpenOptions::new();
    match flags & (oflag::RDONLY | oflag::WRONLY | oflag::RDWR) {
        oflag::WRONLY => opts.write(true),
        oflag::RDWR => opts.read(true).write(true),
        _ => opts.read(true),
    };
    opts.append(flags & oflag::APPEND != 0).truncate(flags & oflag::TRUNC != 0);
    if flags & oflag::CREATE != 0 {
        if flags & oflag::EXCL != 0 {
            opts.create_new(true);
        } else {
            opts.create(true);
        }
    }
    opts
}

#[cfg(unix)]
fn platform_options(opts: &mut fs::OpenOptions, flags: i32, mode: u32) {
    use std::os::unix::fs::OpenOptionsExt;
    let known = oflag::RDONLY | oflag::WRONLY | oflag::RDWR | oflag::APPEND | oflag::CREATE | oflag::EXCL | oflag::TRUNC;
    opts.custom_flags((flags & !known & !libc::O_ACCMODE) | libc::O_CLOEXEC).mode(mode & 0o7777);
}

#[cfg(not(unix))]
fn platform_options(opts: &mut fs::OpenOptions, flags: i32, _mode: u32) {
    use std::os::windows::fs::OpenOptionsExt;
    if flags & oflag::SYNC == oflag::SYNC {
        opts.custom_flags(0x8000_0000); // FILE_FLAG_WRITE_THROUGH
    }
}

/// open(2) for a flag word of [`oflag`] bits; on unix any other bit (`O_DIRECT`, `O_DSYNC`, ...) is passed through
/// and the descriptor is close-on-exec. `mode` are the permission bits of a created file (the umask applies).
pub fn open_file(path: impl AsRef<Path>, flags: i32, mode: u32) -> io::Result<fs::File> {
    let mut opts = access_options(flags);
    platform_options(&mut opts, flags, mode);
    opts.open(path)
}

/// Closes `file` and reports the error of close(2): a failed earlier write (NFS, quota) can surface only here, while
/// dropping the `File` ignores it.
pub fn close(file: fs::File) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::fd::IntoRawFd;
        // SAFETY: `into_raw_fd` hands over sole ownership of the descriptor, so it is closed exactly once.
        if unsafe { libc::close(file.into_raw_fd()) } != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
    #[cfg(not(unix))]
    {
        drop(file);
        Ok(())
    }
}

#[cfg(unix)]
fn read_at_once(file: &fs::File, buf: &mut [u8], offset: u64) -> io::Result<usize> {
    std::os::unix::fs::FileExt::read_at(file, buf, offset)
}

#[cfg(windows)]
fn read_at_once(file: &fs::File, buf: &mut [u8], offset: u64) -> io::Result<usize> {
    std::os::windows::fs::FileExt::seek_read(file, buf, offset)
}

/// Reads from `offset` until `buf` is full or the file ends, without moving the file position; returns the byte count
/// (a short count means the end of the file, 0 means `offset` is at or past it).
pub fn read_at(file: &fs::File, buf: &mut [u8], offset: u64) -> io::Result<usize> {
    let mut done = 0;
    while done < buf.len() {
        match read_at_once(file, &mut buf[done..], offset + done as u64) {
            Ok(0) => break,
            Ok(n) => done += n,
            Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
            Err(err) => return Err(err),
        }
    }
    Ok(done)
}
