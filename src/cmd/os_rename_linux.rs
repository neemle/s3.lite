//! PORT OF go-src/cmd/os-rename_linux.go (30 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)]
use super::*;
use crate::prelude::*;

//go:build linux
// RenameSys is low level call in case of Linux this uses syscall.Rename() directly.
#[cfg(target_os = "linux")]
pub fn RenameSys(src: &str, dst: &str) -> Result<()> {
    crate::vendor::syscall::Rename(src, dst)
}
