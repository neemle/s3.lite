//! PORT OF go-src/internal/disk/type_windows.go (62 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// GetVolumeInformation provides windows drive volume information.
// TODO(port): golang.org/x/sys/windows lazy DLL -> direct extern "system" kernel32 binding.
#[link(name = "kernel32")]
extern "system" {
    pub fn GetVolumeInformationW(
        lpRootPathName: *const u16,
        lpVolumeNameBuffer: *mut u16,
        nVolumeNameSize: u32,
        lpVolumeSerialNumber: *mut u32,
        lpMaximumComponentLength: *mut u32,
        lpFileSystemFlags: *mut u32,
        lpFileSystemNameBuffer: *mut u16,
        nFileSystemNameSize: u32,
    ) -> i32;
}

// filepath.VolumeName on windows (drive letter or UNC prefix)
fn VolumeName(path: &str) -> String {
    let b = path.as_bytes();
    if b.len() >= 2 && b[1] == b':' && (b[0] as char).is_ascii_alphabetic() {
        return path[..2].to_string();
    }
    // TODO(port): UNC volume names (\\host\share)
    String::new()
}

// getFSType returns the filesystem type of the underlying mounted filesystem
pub fn getFSType(path: &str) -> String {
    let (volumeNameSize, nFileSystemNameSize) = (260u32, 260u32);
    let mut lpVolumeSerialNumber: u32 = 0;
    let (mut lpFileSystemFlags, mut lpMaximumComponentLength): (u32, u32) = (0, 0);
    let mut lpFileSystemNameBuffer = [0u16; 260];
    let mut volumeName = [0u16; 260];
    let ps: Vec<u16> = {
        use std::os::windows::ffi::OsStrExt;
        std::ffi::OsStr::new(&VolumeName(path)).encode_wide().chain(std::iter::once(0)).collect()
    };

    // Extract values safely
    // BOOL WINAPI GetVolumeInformation(
    // _In_opt_  LPCTSTR lpRootPathName,
    // _Out_opt_ LPTSTR  lpVolumeNameBuffer,
    // _In_      DWORD   nVolumeNameSize,
    // _Out_opt_ LPDWORD lpVolumeSerialNumber,
    // _Out_opt_ LPDWORD lpMaximumComponentLength,
    // _Out_opt_ LPDWORD lpFileSystemFlags,
    // _Out_opt_ LPTSTR  lpFileSystemNameBuffer,
    // _In_      DWORD   nFileSystemNameSize
    // );

    unsafe {
        GetVolumeInformationW(
            ps.as_ptr(),
            volumeName.as_mut_ptr(),
            volumeNameSize,
            &mut lpVolumeSerialNumber,
            &mut lpMaximumComponentLength,
            &mut lpFileSystemFlags,
            lpFileSystemNameBuffer.as_mut_ptr(),
            nFileSystemNameSize,
        );
    }

    let end = lpFileSystemNameBuffer.iter().position(|&c| c == 0).unwrap_or(lpFileSystemNameBuffer.len());
    String::from_utf16_lossy(&lpFileSystemNameBuffer[..end])
}
