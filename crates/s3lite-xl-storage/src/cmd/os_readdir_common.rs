//! PORT OF go-src/cmd/os-readdir-common.go (36 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::host::XlStorageHost;

// Options for readDir function call
#[derive(Clone, Default, Debug)]
pub(crate) struct ReadDirOpts {
    // The maximum number of entries to return
    pub count: isize,
    // Follow directory symlink
    pub follow_dir_symlink: bool,
}

// Return all the entries at the directory dirPath.
pub fn read_dir(host: &dyn XlStorageHost, dir_path: &str) -> Result<Vec<String>> {
    read_dir_with_opts(host, dir_path, ReadDirOpts { count: -1, ..Default::default() })
}

// Return up to count entries at the directory dirPath.
pub fn read_dir_n(host: &dyn XlStorageHost, dir_path: &str, count: isize) -> Result<Vec<String>> {
    read_dir_with_opts(host, dir_path, ReadDirOpts { count, ..Default::default() })
}
