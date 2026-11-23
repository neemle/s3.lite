//! Layered `cmd` namespace of this crate (technique E3 of the workspace split plan): the Go package `cmd` is one
//! namespace, so the moved stems keep their `use super::*;` and find the names of the lower crates and of the relocated
//! items here, exactly as they found them in the monolith.
#![warn(unused_must_use)]

// Names the stems of this crate used to get from sibling stems of `cmd` that live in lower crates (private `use`:
// visible to the child modules through their `use super::*`, not re-exported).
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;

pub(crate) mod bitrot;
pub(crate) mod bitrot_streaming;
pub(crate) mod bitrot_whole;
pub(crate) mod erasure_coding;
pub(crate) mod erasure_decode;
pub(crate) mod erasure_encode;
pub(crate) mod erasure_healing_common;
pub(crate) mod erasure_metadata;
pub(crate) mod erasure_metadata_utils;
pub(crate) mod erasure_utils;
pub(crate) mod format_erasure;
pub(crate) mod shard_coder;

pub use bitrot::*;
pub use bitrot_streaming::*;
pub(crate) use bitrot_whole::*;
pub use erasure_coding::*;
pub use erasure_decode::*;
pub(crate) use erasure_encode::*;
pub use erasure_encode::EncodeSink;
pub use erasure_healing_common::*;
pub use erasure_metadata::*;
pub use erasure_metadata_utils::*;
pub(crate) use erasure_utils::*;
pub use format_erasure::*;
pub use shard_coder::*;
