//! PORT OF go-src/cmd/xl-storage_noatime_supported.go (34 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
//go:build unix && !darwin && !freebsd

// Disallow updating access times
// Add non-block to avoid syscall to attempt to set epoll on files.
#[cfg(all(unix, not(target_os = "macos"), not(target_os = "freebsd")))]
pub static readMode: i32 = 0 /* os.O_RDONLY */ | 0x40000 | libc::O_NONBLOCK; // O_NOATIME

// Write with data sync only used only for `xl.meta` writes
#[cfg(all(unix, not(target_os = "macos"), not(target_os = "freebsd")))]
pub static writeMode: i32 = 0x1000 | libc::O_NONBLOCK; // O_DSYNC
