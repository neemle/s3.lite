//! PORT OF go-src/internal/disk/fdatasync_unix.go (36 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// Fdatasync is fsync on freebsd/darwin
pub fn Fdatasync(f: &std::fs::File) -> Result<()> {
    use std::os::unix::io::AsRawFd;
    let r = unsafe { libc::fsync(f.as_raw_fd()) };
    if r < 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(())
}

// FadviseDontNeed is a no-op
pub fn FadviseDontNeed(f: &std::fs::File) -> Result<()> {
    Ok(())
}
