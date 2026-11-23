//! The list limits of the S3 API (they live in `s3lite-types`: the lock table of this node is bounded by the same number).

pub use s3lite_types::reloc::misc::{MAX_DELETE_LIST, MAX_OBJECT_LIST, MAX_UPLOADS_LIST};
