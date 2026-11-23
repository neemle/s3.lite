//! Layered `cmd` namespace of this crate (technique E3 of the workspace split plan): the Go package `cmd` is one
//! namespace, so the moved stems keep their `use super::*;` and find the names of the lower crates here, exactly as
//! they found them in the monolith.
#![warn(unused_must_use)]

// Names the stems of this crate used to get from sibling stems of `cmd` that live in lower crates (private `use`:
// visible to the child modules through their `use super::*`, not re-exported).
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_msgp as msgp;
use s3lite_kernel::domain::kernel::pathjoin::path_join;

use crate::host::{DefaultMetacacheHost, DeleteAllSupport, MetacacheHost};
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use crate::peer::MetacachePeerRef;

mod support;
pub mod metacache;
pub(crate) mod metacache_bucket;
pub(crate) mod metacache_entries;
pub(crate) mod metacache_gen;
pub(crate) mod metacache_manager;
pub(crate) mod metacache_marker;
pub mod metacache_set;
pub(crate) mod metacache_set_gen;
pub(crate) mod metacache_stream;

pub use metacache::*;
pub use metacache_bucket::*;
pub use metacache_entries::*;
pub use metacache_gen::*;
pub use metacache_manager::*;
pub use metacache_marker::*;
pub use metacache_set::*;
pub use metacache_stream::*;
