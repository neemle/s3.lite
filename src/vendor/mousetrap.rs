//! vendor shim `mousetrap` (owner: G4) -- stand-in for github.com/inconshreveable/mousetrap.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;

#[cfg(windows)]
mod sys {
    pub const TH32CS_SNAPPROCESS: u32 = 0x00000002;
    pub const INVALID_HANDLE_VALUE: isize = -1;

    #[repr(C)]
    pub struct ProcessEntry32W {
        pub dwSize: u32,
        pub cntUsage: u32,
        pub th32ProcessID: u32,
        pub th32DefaultHeapID: usize,
        pub th32ModuleID: u32,
        pub cntThreads: u32,
        pub th32ParentProcessID: u32,
        pub pcPriClassBase: i32,
        pub dwFlags: u32,
        pub szExeFile: [u16; 260],
    }

    #[link(name = "kernel32")]
    extern "system" {
        pub fn CreateToolhelp32Snapshot(dwFlags: u32, th32ProcessID: u32) -> isize;
        pub fn Process32FirstW(hSnapshot: isize, lppe: *mut ProcessEntry32W) -> i32;
        pub fn Process32NextW(hSnapshot: isize, lppe: *mut ProcessEntry32W) -> i32;
        pub fn CloseHandle(hObject: isize) -> i32;
    }
}

/// getProcessEntry finds the process entry of `pid` via a toolhelp snapshot.
#[cfg(windows)]
fn getProcessEntry(pid: u32) -> Result<sys::ProcessEntry32W> {
    unsafe {
        let snapshot = sys::CreateToolhelp32Snapshot(sys::TH32CS_SNAPPROCESS, 0);
        if snapshot == sys::INVALID_HANDLE_VALUE {
            return Err(anyhow!("CreateToolhelp32Snapshot failed"));
        }
        let mut entry: sys::ProcessEntry32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<sys::ProcessEntry32W>() as u32;
        let mut ok = sys::Process32FirstW(snapshot, &mut entry);
        let mut found = false;
        while ok != 0 {
            if entry.th32ProcessID == pid {
                found = true;
                break;
            }
            ok = sys::Process32NextW(snapshot, &mut entry);
        }
        sys::CloseHandle(snapshot);
        if found {
            Ok(entry)
        } else {
            Err(anyhow!("process {} not found", pid))
        }
    }
}

/// StartedByExplorer returns true if the program was invoked by the user double-clicking
/// on the executable from explorer.exe.
#[cfg(windows)]
pub fn StartedByExplorer() -> bool {
    let pid = std::process::id();
    let pentry = match getProcessEntry(pid) {
        Ok(e) => e,
        Err(_) => return false,
    };
    let parentEntry = match getProcessEntry(pentry.th32ParentProcessID) {
        Ok(e) => e,
        Err(_) => return false,
    };
    let len = parentEntry.szExeFile.iter().position(|&c| c == 0).unwrap_or(260);
    let name = String::from_utf16_lossy(&parentEntry.szExeFile[..len]);
    name == "explorer.exe"
}

/// StartedByExplorer is always false off Windows.
#[cfg(not(windows))]
pub fn StartedByExplorer() -> bool {
    false
}
