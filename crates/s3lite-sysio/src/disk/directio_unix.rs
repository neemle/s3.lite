//! PORT OF go-src/internal/disk/directio_unix.go (54 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// OpenFileDirectIO - bypass kernel cache.
// TODO(port): flag/perm are Go os.OpenFile flags; here raw libc flags + mode.
pub fn open_file_direct_io(file_path: &str, flag: i32, perm: u32) -> Result<std::fs::File> {
    // TODO(port): github.com/ncw/directio.OpenFile (adds O_DIRECT on linux)
    use std::os::unix::fs::OpenOptionsExt;
    let mut options = std::fs::OpenOptions::new();
    let flag = flag | libc::O_DIRECT;
    options.custom_flags(flag).mode(perm);
    options.read(true);
    if flag & (libc::O_WRONLY | libc::O_RDWR) != 0 {
        options.write(true);
    }
    Ok(options.open(file_path)?)
}

// DisableDirectIO - disables directio mode.
pub fn disable_direct_io(f: &std::fs::File) -> Result<()> {
    use std::os::unix::io::AsRawFd;
    let fd = f.as_raw_fd();
    let flag = unsafe { libc::fcntl(fd, libc::F_GETFL, 0) };
    if flag < 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    let flag = flag & !libc::O_DIRECT;
    let result = unsafe { libc::fcntl(fd, libc::F_SETFL, flag) };
    if result < 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(())
}

// AlignedBlock - pass through to directio implementation.
pub fn aligned_block(block_size: usize) -> AlignedBuf {
    AlignedBuf::new(block_size)
}
