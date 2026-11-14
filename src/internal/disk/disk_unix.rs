//! PORT OF go-src/internal/disk/disk_unix.go (41 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// SameDisk reports whether di1 and di2 describe the same disk.
pub fn SameDisk(disk1: &str, disk2: &str) -> Result<bool> {
    use std::os::unix::fs::MetadataExt;
    let st1 = std::fs::metadata(disk1)?;
    let st2 = std::fs::metadata(disk2)?;

    Ok(st1.dev() == st2.dev())
}
