//! PORT OF go-src/internal/disk/type_bsd.go (30 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// getFSType returns the filesystem type of the underlying mounted filesystem
#[cfg(any(target_os = "macos", target_os = "freebsd", target_os = "dragonfly", target_os = "openbsd"))]
pub fn getFSType(fstype: &[libc::c_char]) -> String {
    let mut b: Vec<u8> = vec![0u8; fstype.len()];
    for (i, v) in fstype.iter().enumerate() {
        b[i] = *v as u8;
    }
    String::from_utf8_lossy(&b).to_string()
}
