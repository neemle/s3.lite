//! PORT OF go-src/internal/disk/root_disk.go (29 lines)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// IsRootDisk returns if diskPath belongs to root-disk, i.e the disk mounted at "/"
pub fn IsRootDisk(diskPath: &str, rootDisk: &str) -> Result<bool> {
    SameDisk(diskPath, rootDisk)
}
