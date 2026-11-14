//! PORT OF go-src/internal/mountinfo/mountinfo_windows.go (65 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// go:build windows
#[cfg(windows)]
use std::path::Path;

// CheckCrossDevice - check if any input path has multiple sub-mounts.
// this is a dummy function and returns nil for now.
#[cfg(windows)]
pub fn CheckCrossDevice(paths: &[String]) -> Result<()> {
    Ok(())
}

// mountPointCache contains results of IsLikelyMountPoint
#[cfg(windows)]
pub static mountPointCache: once_cell::sync::Lazy<parking_lot::Mutex<HashMap<String, bool>>> =
    once_cell::sync::Lazy::new(|| parking_lot::Mutex::new(HashMap::new()));

// IsLikelyMountPoint determines if a directory is a mountpoint.
#[cfg(windows)]
pub fn IsLikelyMountPoint(path: &str) -> bool {
    use windows_sys::Win32::Storage::FileSystem::{
        GetDriveTypeW, GetVolumePathNameW,
    };
    // windows-sys keeps these under Win32::System::WindowsProgramming; values from fileapi.h
    const DRIVE_REMOVABLE: u32 = 2;
    const DRIVE_FIXED: u32 = 3;
    const DRIVE_REMOTE: u32 = 4;
    const DRIVE_RAMDISK: u32 = 6;

    // filepath.Dir(path)
    let path: String = match Path::new(path).parent() {
        Some(p) if p.as_os_str().is_empty() => ".".to_string(),
        Some(p) => p.to_string_lossy().to_string(),
        None => path.to_string(),
    };
    if let Some(b) = mountPointCache.lock().get(&path) {
        return *b;
    }
    let wpath: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
    let mut wvolume: Vec<u16> = vec![0u16; path.len() + 1];

    let ok = unsafe { GetVolumePathNameW(wpath.as_ptr(), wvolume.as_mut_ptr(), wvolume.len() as u32) };
    if ok == 0 {
        mountPointCache.lock().insert(path, false);
        return false;
    }

    let t = unsafe { GetDriveTypeW(wvolume.as_ptr()) };
    if t == DRIVE_FIXED || t == DRIVE_REMOVABLE || t == DRIVE_REMOTE || t == DRIVE_RAMDISK {
        // Recognize "fixed", "removable", "remote" and "ramdisk" drives as proper drives
        // which can be treated as an actual mount-point, rest can be ignored.
        // https://docs.microsoft.com/en-us/windows/desktop/api/fileapi/nf-fileapi-getdrivetypew
        mountPointCache.lock().insert(path, true);
        return true;
    }
    mountPointCache.lock().insert(path, false);
    false
}
