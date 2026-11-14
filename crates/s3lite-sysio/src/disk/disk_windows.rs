//! PORT OF go-src/internal/disk/disk_windows.go (26 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// SameDisk reports whether di1 and di2 describe the same disk.
pub fn SameDisk(disk1: &str, disk2: &str) -> Result<bool> {
    Ok(false)
}
