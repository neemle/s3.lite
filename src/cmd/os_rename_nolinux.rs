//! PORT OF go-src/cmd/os-rename_nolinux.go (30 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::vendor::os;

//go:build !linux
// RenameSys is low level call in case of non-Linux this just uses os.Rename()
#[cfg(not(target_os = "linux"))]
pub fn RenameSys(src: &str, dst: &str) -> Result<()> {
    os::Rename(src, dst)
}

// isLinkError reports whether err is (or wraps) an *os.LinkError, the error of os.Rename / os.Link / os.Symlink.
pub fn isLinkError(err: &anyhow::Error) -> bool {
    err.chain().any(|e| e.is::<os::LinkError>())
}
