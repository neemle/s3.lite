//! PORT OF go-src/cmd/os-dirent_ino.go (28 lines)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

//go:build linux && !appengine
pub fn direntInode(dirent: &libc::dirent) -> u64 {
    dirent.d_ino as u64
}
