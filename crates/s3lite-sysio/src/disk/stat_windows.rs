//! PORT OF go-src/internal/disk/stat_windows.go (114 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// TODO(port): golang.org/x/sys/windows lazy DLL -> direct extern "system" kernel32 bindings.
#[link(name = "kernel32")]
extern "system" {
    // GetDiskFreeSpaceEx - https://msdn.microsoft.com/en-us/library/windows/desktop/aa364937(v=vs.85).aspx
    // Retrieves information about the amount of space that is available on a disk volume,
    // which is the total amount of space, the total amount of free space, and the total
    // amount of free space available to the user that is associated with the calling thread.
    pub fn GetDiskFreeSpaceExW(
        lpDirectoryName: *const u16,
        lpFreeBytesAvailable: *mut i64,
        lpTotalNumberOfBytes: *mut i64,
        lpTotalNumberOfFreeBytes: *mut i64,
    ) -> i32;

    // GetDiskFreeSpace - https://msdn.microsoft.com/en-us/library/windows/desktop/aa364935(v=vs.85).aspx
    // Retrieves information about the specified disk, including the amount of free space on the disk.
    pub fn GetDiskFreeSpaceW(
        lpRootPathName: *const u16,
        lpSectorsPerCluster: *mut u32,
        lpBytesPerSector: *mut u32,
        lpNumberOfFreeClusters: *mut u32,
        lpTotalNumberOfClusters: *mut u32,
    ) -> i32;
}

fn StringToUTF16Ptr(s: &str) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    std::ffi::OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

// GetInfo returns total and free bytes available in a directory, e.g. `C:\`.
// It returns free space available to the user (including quota limitations)
//
// https://msdn.microsoft.com/en-us/library/windows/desktop/aa364937(v=vs.85).aspx
pub fn GetInfo(path: &str, _: bool) -> Result<Info> {
    // Stat to know if the path exists.
    std::fs::metadata(path)?;

    let mut lpFreeBytesAvailable: i64 = 0;
    let mut lpTotalNumberOfBytes: i64 = 0;
    let mut lpTotalNumberOfFreeBytes: i64 = 0;

    // Extract values safely
    // BOOL WINAPI GetDiskFreeSpaceEx(
    // _In_opt_  LPCTSTR         lpDirectoryName,
    // _Out_opt_ PULARGE_INTEGER lpFreeBytesAvailable,
    // _Out_opt_ PULARGE_INTEGER lpTotalNumberOfBytes,
    // _Out_opt_ PULARGE_INTEGER lpTotalNumberOfFreeBytes
    // );
    let p = StringToUTF16Ptr(path);
    unsafe {
        GetDiskFreeSpaceExW(
            p.as_ptr(),
            &mut lpFreeBytesAvailable,
            &mut lpTotalNumberOfBytes,
            &mut lpTotalNumberOfFreeBytes,
        );
    }

    if (lpTotalNumberOfFreeBytes as u64) > (lpTotalNumberOfBytes as u64) {
        bail!(
            "detected free space ({}) > total drive space ({}), fs corruption at ({}). please run 'fsck'",
            lpTotalNumberOfFreeBytes as u64,
            lpTotalNumberOfBytes as u64,
            path
        );
    }

    let mut info = Info {
        Total: lpTotalNumberOfBytes as u64,
        Free: lpTotalNumberOfFreeBytes as u64,
        Used: (lpTotalNumberOfBytes as u64) - (lpTotalNumberOfFreeBytes as u64),
        FSType: getFSType(path),
        ..Default::default()
    };

    // Return values of GetDiskFreeSpace()
    let mut lpSectorsPerCluster: u32 = 0;
    let mut lpBytesPerSector: u32 = 0;
    let mut lpNumberOfFreeClusters: u32 = 0;
    let mut lpTotalNumberOfClusters: u32 = 0;

    // Extract values safely
    // BOOL WINAPI GetDiskFreeSpace(
    //   _In_  LPCTSTR lpRootPathName,
    //   _Out_ LPDWORD lpSectorsPerCluster,
    //   _Out_ LPDWORD lpBytesPerSector,
    //   _Out_ LPDWORD lpNumberOfFreeClusters,
    //   _Out_ LPDWORD lpTotalNumberOfClusters
    // );
    unsafe {
        GetDiskFreeSpaceW(
            p.as_ptr(),
            &mut lpSectorsPerCluster,
            &mut lpBytesPerSector,
            &mut lpNumberOfFreeClusters,
            &mut lpTotalNumberOfClusters,
        );
    }

    info.Files = lpTotalNumberOfClusters as u64;
    info.Ffree = lpNumberOfFreeClusters as u64;

    Ok(info)
}

// GetDriveStats returns IO stats of the drive by its major:minor
pub fn GetDriveStats(major: u32, minor: u32) -> Result<IOStats> {
    Err(anyhow!("operation unsupported"))
}
