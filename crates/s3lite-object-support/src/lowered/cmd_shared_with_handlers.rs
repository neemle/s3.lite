//! Items lowered out of `cmd/shared_with_handlers` so that the crates form a DAG (services split, phase A).

use s3lite_metacache::cmd::metacache::Metacache;
use s3lite_time::Timestamp;
use chrono::DateTime;
use chrono::Utc;
use s3lite_admin_types;
use s3lite_s3client as s3client;
use s3lite_kernel::domain::kernel::objnames::SYS_RESERVED_BUCKET;
use crate::internal::config;
use crate::internal::event;
use s3lite_grid::internal::grid;
use s3lite_hash::internal::hash;
use crate::internal::http as xhttp;
use crate::internal::logger;
use s3lite_bucket_rules::internal::bucket::lifecycle;
use s3lite_kernel::pkg::env;
use s3lite_kernel::pkg::sync::errgroup;
use std::sync::LazyLock;
use regex::Regex;
use s3lite_ctx::Ctx;
use std::collections::HashMap;
use std::io::BufRead;
use std::sync::Arc;
pub use s3lite_types::reloc::misc::get_url_scheme;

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
