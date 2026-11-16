//! PORT OF go-src/cmd/os-readdir-common.go (36 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::host::XlStorageHost;

// Options for readDir function call
#[derive(Clone, Default, Debug)]
pub struct readDirOpts {
    // The maximum number of entries to return
    pub count: isize,
    // Follow directory symlink
    pub followDirSymlink: bool,
}

// Return all the entries at the directory dirPath.
pub fn readDir(host: &dyn XlStorageHost, dirPath: &str) -> Result<Vec<String>> {
    readDirWithOpts(host, dirPath, readDirOpts { count: -1, ..Default::default() })
}

// Return up to count entries at the directory dirPath.
pub fn readDirN(host: &dyn XlStorageHost, dirPath: &str, count: isize) -> Result<Vec<String>> {
    readDirWithOpts(host, dirPath, readDirOpts { count, ..Default::default() })
}
