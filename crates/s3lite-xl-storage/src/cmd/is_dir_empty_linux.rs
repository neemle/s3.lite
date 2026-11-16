//! PORT OF go-src/cmd/is-dir-empty_linux.go (43 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::host::XlStorageHost;

#[cfg(unix)]

// Returns true if no error and there is no object or prefix inside this directory
#[cfg(unix)]
pub fn isDirEmpty(host: &dyn XlStorageHost, dirname: &str, legacy: bool) -> bool {
    if legacy {
        // On filesystems such as btrfs, nfs this is not true, so fallback
        // to performing readdir() instead.
        let entries = match readDirN(host, dirname, 1) {
            Ok(entries) => entries,
            Err(_) => return false,
        };
        return entries.len() == 0;
    }
    use std::os::unix::fs::MetadataExt;
    let stat = match std::fs::metadata(dirname) {
        Ok(stat) => stat,
        Err(_) => return false,
    };
    // stat.Mode&syscall.S_IFMT == syscall.S_IFDIR && stat.Nlink == 2
    stat.mode() & (libc::S_IFMT as u32) == (libc::S_IFDIR as u32) && stat.nlink() == 2
}
