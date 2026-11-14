//! PORT OF go-src/internal/disk/type_linux.go (53 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// Go build tag: linux && !s390x && !arm && !386

// fsType2StringMap - list of filesystems supported on linux
#[cfg(all(target_os = "linux", not(any(target_arch = "s390x", target_arch = "arm", target_arch = "x86"))))]
pub fn fsType2StringMap() -> HashMap<&'static str, &'static str> {
    HashMap::from([
        ("1021994", "TMPFS"),
        ("137d", "EXT"),
        ("4244", "HFS"),
        ("4d44", "MSDOS"),
        ("52654973", "REISERFS"),
        ("5346544e", "NTFS"),
        ("58465342", "XFS"),
        ("61756673", "AUFS"),
        ("6969", "NFS"),
        ("ef51", "EXT2OLD"),
        ("ef53", "EXT4"),
        ("f15f", "ecryptfs"),
        ("794c7630", "overlayfs"),
        ("2fc12fc1", "zfs"),
        ("ff534d42", "cifs"),
        ("53464846", "wslfs"),
    ])
}

// getFSType returns the filesystem type of the underlying mounted filesystem
#[cfg(all(target_os = "linux", not(any(target_arch = "s390x", target_arch = "arm", target_arch = "x86"))))]
pub fn getFSType(ftype: i64) -> String {
    let fsTypeHex = format!("{:x}", ftype);
    match fsType2StringMap().get(fsTypeHex.as_str()) {
        None => "UNKNOWN".to_string(),
        Some(s) => s.to_string(),
    }
}
