//! PORT OF go-src/cmd/os-dirent_namelen_bsd.go (27 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

//go:build darwin || freebsd || openbsd || netbsd
#[cfg(any(target_os = "macos", target_os = "freebsd", target_os = "openbsd", target_os = "netbsd"))]
pub fn direntNamlen(dirent: &libc::dirent) -> Result<u64> {
    Ok(dirent.d_namlen as u64)
}
