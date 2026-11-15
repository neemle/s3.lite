//! PORT OF go-src/cmd/os-rename_linux.go (30 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

//go:build linux
// RenameSys is low level call in case of Linux this uses syscall.Rename() directly.
// Go returns the bare syscall.Errno here, which is not an *os.PathError; the failure is reported as an
// os.LinkError, which asPathErr (isSysErrPathNotFound) likewise never treats as a PathError.
#[cfg(target_os = "linux")]
pub fn RenameSys(src: &str, dst: &str) -> Result<()> {
    s3lite_sysio::fsops::rename(src, dst).map_err(Into::into)
}
