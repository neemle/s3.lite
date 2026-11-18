//! O_DIRECT opens and the data sync of a file.
use anyhow::Result;
use std::fs::File;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::io::{AsRawFd, RawFd};

fn check(result: i32) -> std::io::Result<()> {
    if result < 0 { Err(std::io::Error::last_os_error()) } else { Ok(()) }
}

/// Opens `path` bypassing the kernel page cache: the raw libc `flag` plus `O_DIRECT`. The file is readable, and writable
/// when `flag` asks for it; `perm` are the permission bits of a created file.
pub fn open_file_direct_io(path: &str, flag: i32, perm: u32) -> Result<File> {
    let mut options = std::fs::OpenOptions::new();
    options.custom_flags(flag | libc::O_DIRECT).mode(perm).read(true);
    if flag & (libc::O_WRONLY | libc::O_RDWR) != 0 {
        options.write(true);
    }
    Ok(options.open(path)?)
}

fn clear_direct_flag(fd: RawFd) -> std::io::Result<()> {
    // SAFETY: F_GETFL and F_SETFL take no pointer; a bad descriptor is reported as EBADF.
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL, 0) };
    check(flags)?;
    // SAFETY: as above.
    check(unsafe { libc::fcntl(fd, libc::F_SETFL, flags & !libc::O_DIRECT) })
}

/// Clears `O_DIRECT` on an open file, e.g. before an unaligned tail is written.
pub fn disable_direct_io(file: &File) -> Result<()> {
    Ok(clear_direct_flag(file.as_raw_fd())?)
}

/// `fdatasync(2)`: flushes the data of the file, and the metadata only where a later read needs it (the size).
pub fn fdatasync(file: &File) -> Result<()> {
    // SAFETY: a bad descriptor is reported as EBADF.
    Ok(check(unsafe { libc::fdatasync(file.as_raw_fd()) })?)
}

#[cfg(test)]
mod tests;
