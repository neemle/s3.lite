//! PORT OF go-src/cmd/xl-storage_noatime_notsupported.go (32 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
//go:build !unix || darwin || freebsd

// No special option for reads on windows
#[cfg(any(not(unix), target_os = "macos", target_os = "freebsd"))]
pub static readMode: i32 = 0; // os.O_RDONLY

// Write with sync no buffering only used only for `xl.meta` writes
#[cfg(any(not(unix), target_os = "macos", target_os = "freebsd"))]
pub static writeMode: i32 = 0x101000; // os.O_SYNC
