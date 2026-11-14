//! PORT OF go-src/cmd/os-dirent_ino.go (28 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

//go:build (linux || darwin) && !appengine
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub fn direntInode(dirent: &libc::dirent) -> u64 {
    dirent.d_ino as u64
}
