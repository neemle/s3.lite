//! Directory listings.
#![warn(unused_must_use)]
use crate::cmd::os_unix::list_entries;
use base64::Engine as _;
use crate::prelude::Result;
use crate::host::XlStorageHost;

// Return all the entries at the directory dirPath.
pub fn read_dir(host: &dyn XlStorageHost, dir_path: &str) -> Result<Vec<String>> {
    list_entries(host, dir_path, None)
}

// Return up to `limit` entries at the directory dirPath.
pub fn read_dir_n(host: &dyn XlStorageHost, dir_path: &str, limit: usize) -> Result<Vec<String>> {
    list_entries(host, dir_path, Some(limit))
}
