use crate::*;

pub const MULTIPART_META_BUCKET: &str = const_format::concatcp!(RESERVED_METADATA_PREFIX_LOWER, "multipart-v1-bucket");

pub const MULTIPART_META_OBJECT: &str = const_format::concatcp!(RESERVED_METADATA_PREFIX_LOWER, "multipart-v1-object");

// ponytail: keep scan concurrency fixed until the multipart-list benchmark
// establishes a better adaptive limit.
pub const MULTIPART_METADATA_SCAN_CONCURRENCY: usize = 4;
