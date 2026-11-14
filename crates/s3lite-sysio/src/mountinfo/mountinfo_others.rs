//! PORT OF go-src/internal/mountinfo/mountinfo_others.go (32 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// go:build !linux && !windows

// CheckCrossDevice - check if any input path has multiple sub-mounts.
// this is a dummy function and returns nil for now.
#[cfg(not(any(unix, windows)))]
pub fn CheckCrossDevice(paths: &[String]) -> Result<()> {
    Ok(())
}

// IsLikelyMountPoint determines if a directory is a mountpoint.
#[cfg(not(any(unix, windows)))]
pub fn IsLikelyMountPoint(file: &str) -> bool {
    false
}
