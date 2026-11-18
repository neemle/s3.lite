//! PORT OF go-src/cmd/os-dirent_ino.go (28 lines)
#![warn(unused_must_use)]

//go:build linux && !appengine
pub(crate) fn dirent_inode(dirent: &libc::dirent) -> u64 {
    dirent.d_ino as u64
}
