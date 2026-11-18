//! PORT OF go-src/internal/disk/root_disk.go (29 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// IsRootDisk returns if diskPath belongs to root-disk, i.e the disk mounted at "/"
pub fn is_root_disk(disk_path: &str, root_disk: &str) -> Result<bool> {
    same_disk(disk_path, root_disk)
}
