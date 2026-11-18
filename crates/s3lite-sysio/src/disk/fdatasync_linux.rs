//! PORT OF go-src/internal/disk/fdatasync_linux.go (47 lines)
#![warn(unused_must_use)]
use crate::prelude::*;

// Fdatasync - fdatasync() is similar to fsync(), but does not flush modified metadata
// unless that metadata is needed in order to allow a subsequent data retrieval
// to  be  correctly  handled.   For example, changes to st_atime or st_mtime
// (respectively, time of last access and time of last modification; see inode(7))
// do not require flushing because they are not necessary for a subsequent data
// read to be handled correctly. On the other hand, a change to the file size
// (st_size, as made by say ftruncate(2)), would require a metadata flush.
//
// The aim of fdatasync() is to reduce disk activity for applications that
// do not require all metadata to be synchronized with the disk.
pub fn fdatasync(f: &std::fs::File) -> Result<()> {
    use std::os::unix::io::AsRawFd;
    let result = unsafe { libc::fdatasync(f.as_raw_fd()) };
    if result < 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(())
}
