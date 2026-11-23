//! Directory listings.
#![warn(unused_must_use)]
use crate::cmd::os_unix::list_entries;
use s3lite_types::prelude::Result;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use crate::host::XlStorageHost;

// Return all the entries at the directory dirPath.
pub fn read_dir(host: &dyn XlStorageHost, dir_path: &str) -> Result<Vec<String>> {
    list_entries(host, dir_path, None)
}

// Return up to `limit` entries at the directory dirPath.
pub fn read_dir_n(host: &dyn XlStorageHost, dir_path: &str, limit: usize) -> Result<Vec<String>> {
    list_entries(host, dir_path, Some(limit))
}
