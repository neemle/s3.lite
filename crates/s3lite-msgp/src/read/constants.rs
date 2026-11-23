use crate::error::{
    ArrayError, err_short_bytes, int_overflow, recursion_error, type_err, uint_below_zero,
    uint_overflow,
};
use crate::go::go_string_from_bytes;
use anyhow::{Error, Result, anyhow};
use s3lite_time::Timestamp;

/// Maximum nesting `skip` follows before it fails (a hostile peer must not be able to abort the node). Legitimate
/// messages nest a handful of levels; the Go limit (100k) overflows a Rust thread stack on hostile input.
pub(super) const MAX_SKIP_DEPTH: usize = 1_000;
