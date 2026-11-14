//! PORT OF go-src/internal/ioutil/read_file_noatime_supported.go (27 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
//go:build !windows && !darwin && !freebsd

// os.O_RDONLY | 0x40000 // read with O_NOATIME
#[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "freebsd")))]
pub static readMode: i32 = 0 | 0x40000;
