//! Items lowered out of `cmd/shared_with_handlers` so that the crates form a DAG (services split, phase A).

use std::sync::LazyLock;
use regex::Regex;

// When an upload exceeds encryptBufferThreshold ...
pub const ENCRYPT_BUFFER_THRESHOLD: i64 = 1 << 20;

// add an input buffer of this size.
pub const ENCRYPT_BUFFER_SIZE: i64 = 1 << 20;

// canonicalizeETag returns ETag with leading and trailing double-quotes removed,
// if any present
pub fn canonicalize_e_tag(etag: &str) -> String {
    ETAG_REGEX.replace_all(etag, "$1").to_string()
}

pub static ETAG_REGEX: LazyLock<Regex> = LazyLock::new(|| Regex::new("\"*?([^\"]*?)\"*?$").unwrap());
