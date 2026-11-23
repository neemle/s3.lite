//! PORT OF go-src/cmd/is-dir-empty_linux.go (43 lines)
#![warn(unused_must_use)]
use crate::cmd::os_readdir_common::read_dir_n;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use crate::host::XlStorageHost;

// Returns true if no error and there is no object or prefix inside this directory
pub fn is_dir_empty(host: &dyn XlStorageHost, dirname: &str, legacy: bool) -> bool {
    if legacy {
        // On filesystems such as btrfs, nfs this is not true, so fallback
        // to performing readdir() instead.
        let Ok(entries) = read_dir_n(host, dirname, 1) else { return false };
        return entries.is_empty();
    }
    use std::os::unix::fs::MetadataExt;
    let Ok(stat) = std::fs::metadata(dirname) else { return false };
    // stat.Mode&syscall.S_IFMT == syscall.S_IFDIR && stat.Nlink == 2
    stat.mode() & (libc::S_IFMT as u32) == (libc::S_IFDIR as u32) && stat.nlink() == 2
}
