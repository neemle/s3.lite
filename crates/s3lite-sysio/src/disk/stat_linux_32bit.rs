//! PORT OF go-src/internal/disk/stat_linux_32bit.go (89 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// Go build tag: (linux && arm) || (linux && 386)
// All items are cfg-gated so they do not clash with the other linux stat files.

// fsType2StringMap - list of filesystems supported on linux
#[cfg(any(target_arch = "arm", target_arch = "x86"))]
pub(crate) fn fs_type2_string_map() -> HashMap<&'static str, &'static str> {
    HashMap::from([
        ("1021994", "TMPFS"),
        ("137d", "EXT"),
        ("4244", "HFS"),
        ("4d44", "MSDOS"),
        ("52654973", "REISERFS"),
        ("5346544e", "NTFS"),
        ("58465342", "XFS"),
        ("61756673", "AUFS"),
        ("6969", "NFS"),
        ("ef51", "EXT2OLD"),
        ("ef53", "EXT4"),
        ("f15f", "ecryptfs"),
        ("794c7630", "overlayfs"),
        ("2fc12fc1", "zfs"),
        ("ff534d42", "cifs"),
        ("53464846", "wslfs"),
    ])
}

// getFSType returns the filesystem type of the underlying mounted filesystem
#[cfg(any(target_arch = "arm", target_arch = "x86"))]
pub(crate) fn get_fs_type(ftype: i32) -> String {
    let fs_type_hex = format!("{:x}", ftype as i64);
    match fs_type2_string_map().get(fs_type_hex.as_str()) {
        None => "UNKNOWN".to_string(),
        Some(s) => s.to_string(),
    }
}

// GetInfo returns total and free bytes available in a directory, e.g. `/`.
#[cfg(any(target_arch = "arm", target_arch = "x86"))]
pub fn get_info(path: &str, _: bool) -> Result<Info> {
    let mut s: libc::statfs = unsafe { std::mem::zeroed() };
    let cpath = std::ffi::CString::new(path)?;
    let r = unsafe { libc::statfs(cpath.as_ptr(), &mut s) };
    if r != 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    let reserved_blocks = (s.f_bfree - s.f_bavail) as u64;
    let mut info = Info {
        total: (s.f_frsize as u64) * (s.f_blocks as u64 - reserved_blocks),
        free: (s.f_frsize as u64) * (s.f_bavail as u64),
        files: s.f_files as u64,
        ffree: s.f_ffree as u64,
        fs_type: get_fs_type(s.f_type as i32),
        ..Default::default()
    };
    // Check for overflows.
    // upstream issue 8035
    // XFS can show wrong values at times error out
    // in such scenarios.
    if info.free > info.total {
        bail!("detected free space ({}) > total drive space ({}), fs corruption at ({}). please run 'fsck'", info.free, info.total, path);
    }
    info.used = info.total - info.free;
    Ok(info)
}

// GetDriveStats returns IO stats of the drive by its major:minor
#[cfg(any(target_arch = "arm", target_arch = "x86"))]
pub fn get_drive_stats(major: u32, minor: u32) -> Result<IOStats> {
    Err(anyhow!("operation unsupported"))
}
