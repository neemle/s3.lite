//! PORT OF go-src/cmd/os-dirent_fileino.go (27 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

//go:build freebsd || openbsd || netbsd
#[cfg(any(target_os = "freebsd", target_os = "openbsd", target_os = "netbsd"))]
pub fn direntInode(dirent: &libc::dirent) -> u64 {
    dirent.d_fileno as u64
}
