//! PORT OF go-src/internal/disk/stat_bsd.go (54 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// GetInfo returns total and free bytes available in a directory, e.g. `/`.
// TODO(port): Go build tag is darwin || dragonfly; Statfs_t fields below are the BSD/darwin ones.
#[cfg(any(target_os = "macos", target_os = "dragonfly", target_os = "freebsd"))]
pub fn GetInfo(path: &str, _: bool) -> Result<Info> {
    let mut s: libc::statfs = unsafe { std::mem::zeroed() };
    let cpath = std::ffi::CString::new(path)?;
    let r = unsafe { libc::statfs(cpath.as_ptr(), &mut s) };
    if r != 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    let reservedBlocks = (s.f_bfree - s.f_bavail) as u64;
    let mut info = Info {
        Total: (s.f_bsize as u64) * (s.f_blocks as u64 - reservedBlocks),
        Free: (s.f_bsize as u64) * (s.f_bavail as u64),
        Files: s.f_files as u64,
        Ffree: s.f_ffree as u64,
        FSType: getFSType(&s.f_fstypename[..]),
        ..Default::default()
    };
    if info.Free > info.Total {
        bail!("detected free space ({}) > total drive space ({}), fs corruption at ({}). please run 'fsck'", info.Free, info.Total, path);
    }
    info.Used = info.Total - info.Free;
    Ok(info)
}

// GetDriveStats returns IO stats of the drive by its major:minor
pub fn GetDriveStats(major: u32, minor: u32) -> Result<IOStats> {
    Err(anyhow!("operation unsupported"))
}
