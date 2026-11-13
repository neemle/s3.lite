//! PORT OF go-src/internal/disk/directio_darwin.go (47 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)]
use super::*;
use crate::prelude::*;

// ODirectPlatform indicates if the platform supports O_DIRECT
pub const ODirectPlatform: bool = true;

// OpenFileDirectIO - bypass kernel cache.
// TODO(port): flag/perm are Go os.OpenFile flags; here raw libc flags + mode.
pub fn OpenFileDirectIO(filePath: &str, flag: i32, perm: u32) -> Result<std::fs::File> {
    // TODO(port): github.com/ncw/directio.OpenFile (darwin: open + F_NOCACHE)
    use std::os::unix::fs::OpenOptionsExt;
    let mut o = std::fs::OpenOptions::new();
    o.custom_flags(flag).mode(perm);
    o.read(true);
    if flag & (libc::O_WRONLY | libc::O_RDWR) != 0 {
        o.write(true);
    }
    let f = o.open(filePath)?;
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::io::AsRawFd;
        unsafe { libc::fcntl(f.as_raw_fd(), libc::F_NOCACHE, 1) };
    }
    Ok(f)
}

// DisableDirectIO - disables directio mode.
pub fn DisableDirectIO(f: &std::fs::File) -> Result<()> {
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::io::AsRawFd;
        let fd = f.as_raw_fd();
        let r = unsafe { libc::fcntl(fd, libc::F_NOCACHE, 0) };
        if r < 0 {
            return Err(std::io::Error::last_os_error().into());
        }
    }
    Ok(())
}

// AlignedBlock - pass through to directio implementation.
pub fn AlignedBlock(blockSize: usize) -> Vec<u8> {
    // TODO(port): directio.AlignedBlock (4096-aligned buffer); Vec<u8> is not aligned.
    vec![0u8; blockSize]
}
