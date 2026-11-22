//! Small file system operations whose exact semantics the disk layout relies on, written over `std::fs`.
//!
//! `std` has the primitives but not these contracts, so they are named here instead of being re-derived at every call
//! site:
//!
//! * [`remove`] deletes a file *or* an empty directory (`std` needs two calls and picks the wrong error);
//! * [`remove_all`] treats a missing path as success and never follows a symlink out of the tree;
//! * [`mkdir`] applies the permission bits at creation time (before the umask);
//! * [`open_file`] opens with a flag word of [`oflag`] bits, [`close`] reports the error of `close(2)`, [`read_at`] reads
//!   without moving the file position.
//!
//! Every function returns the raw `io::Error`, so callers classify failures with `ErrorKind` or `raw_os_error`.

use std::fs;
use std::io;
use std::os::unix::fs::FileExt;
use std::path::Path;

/// Creates one directory with the permission bits `mode` (the umask still applies).
pub fn mkdir(path: impl AsRef<Path>, mode: u32) -> io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    fs::DirBuilder::new().mode(mode & 0o7777).create(path)
}

/// Removes a file, a symlink or an empty directory. When both attempts fail the error of the directory removal is
/// reported, unless the path is not a directory at all (then the file removal error is the meaningful one).
pub fn remove(path: impl AsRef<Path>) -> io::Result<()> {
    let path = path.as_ref();
    let file_error = match fs::remove_file(path) {
        Ok(()) => return Ok(()),
        Err(error) => error,
    };
    match fs::remove_dir(path) {
        Err(directory_error) if directory_error.raw_os_error() != Some(libc::ENOTDIR) => Err(directory_error),
        Ok(()) => Ok(()),
        Err(_) => Err(file_error),
    }
}

/// Removes `path` and everything below it; a missing path (and the empty path) is success. A symlink is removed, not
/// followed.
pub fn remove_all(path: impl AsRef<Path>) -> io::Result<()> {
    let path = path.as_ref();
    if path.as_os_str().is_empty() {
        return Ok(());
    }
    let removed = fs::symlink_metadata(path).and_then(|metadata| if metadata.is_dir() { fs::remove_dir_all(path) } else { fs::remove_file(path) });
    match removed {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

/// Flag bits of [`open_file`]: the libc values.
pub mod oflag {
    pub const RDONLY: i32 = libc::O_RDONLY;
    pub const WRONLY: i32 = libc::O_WRONLY;
    pub(crate) const RDWR: i32 = libc::O_RDWR;
    pub const APPEND: i32 = libc::O_APPEND;
    pub const CREATE: i32 = libc::O_CREAT;
    pub const EXCL: i32 = libc::O_EXCL;
    pub const TRUNC: i32 = libc::O_TRUNC;
}

/// open(2) for a flag word of [`oflag`] bits; any other bit (`O_DIRECT`, `O_DSYNC`, ...) is passed through
/// and the descriptor is close-on-exec. `mode` are the permission bits of a created file (the umask applies).
pub fn open_file(path: impl AsRef<Path>, flags: i32, mode: u32) -> io::Result<fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    let mut options = fs::OpenOptions::new();
    match flags & libc::O_ACCMODE {
        oflag::WRONLY => options.write(true),
        oflag::RDWR => options.read(true).write(true),
        _ => options.read(true),
    };
    options.append(flags & oflag::APPEND != 0).truncate(flags & oflag::TRUNC != 0);
    if flags & oflag::CREATE != 0 {
        if flags & oflag::EXCL != 0 {
            options.create_new(true);
        } else {
            options.create(true);
        }
    }
    let known = oflag::APPEND | oflag::CREATE | oflag::EXCL | oflag::TRUNC;
    options.custom_flags((flags & !known & !libc::O_ACCMODE) | libc::O_CLOEXEC).mode(mode & 0o7777);
    options.open(path)
}

/// Closes `file` and reports the error of close(2): a failed earlier write (NFS, quota) can surface only here, while
/// dropping the `File` ignores it.
pub fn close(file: fs::File) -> io::Result<()> {
    use std::os::fd::IntoRawFd;
    close_descriptor(file.into_raw_fd())
}

fn close_descriptor(descriptor: i32) -> io::Result<()> {
    // SAFETY: the caller owns `descriptor` and does not use it again; a bad descriptor is reported as EBADF.
    if unsafe { libc::close(descriptor) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Reads from `offset` until `buffer` is full or the file ends, without moving the file position; returns the byte
/// count (a short count means the end of the file, 0 means `offset` is at or past it).
pub fn read_at(file: &impl FileExt, buffer: &mut [u8], offset: u64) -> io::Result<usize> {
    let mut done = 0;
    while done < buffer.len() {
        match file.read_at(&mut buffer[done..], offset + done as u64) {
            Ok(0) => break,
            Ok(count) => done += count,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    Ok(done)
}

#[cfg(test)]
mod tests;
