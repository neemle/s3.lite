//! PORT OF go-src/internal/disk/root_disk.go (29 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// IsRootDisk returns if diskPath belongs to root-disk, i.e the disk mounted at "/"
pub fn IsRootDisk(diskPath: &str, rootDisk: &str) -> Result<bool> {
    // On windows this function is not implemented: SameDisk (disk_windows.rs) reports false there.
    SameDisk(diskPath, rootDisk)
}
