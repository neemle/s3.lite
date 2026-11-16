//! Layered `cmd` namespace of this crate (technique E3 of the workspace split plan): the Go package `cmd` is one
//! namespace, so the moved stems keep their `use super::*;` and find the names of the lower crates and of the relocated
//! items here, exactly as they found them in the monolith.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]

// Names the stems of this crate used to get from sibling stems of `cmd` that live in lower crates (private `use`:
// visible to the child modules through their `use super::*`, not re-exported).
use s3lite_types::cmd::*;
use s3lite_types::domain::types::*;
use s3lite_types::reloc::{
    api_errors::*, api_shapes::*, erasure::*, hostnet::*, iam::*, ilm::*, layout::*, locking::*, misc::*, readers::*,
    replication::*, reserved::*, usage::*, usage_cache::*, xl_consts::*,
};
use s3lite_ports::cmd::*;
use s3lite_msgp as msgp;
use s3lite_kernel::domain::kernel::hostaddr::*;
use s3lite_kernel::domain::kernel::miscutil::*;
use s3lite_kernel::domain::kernel::objnames::*;
use s3lite_kernel::domain::kernel::pathjoin::pathJoin;
use s3lite_kernel::domain::kernel::global_context::GlobalContext;
use crate::support::*;
use crate::env::*;

pub mod bitrot;
pub mod bitrot_streaming;
pub mod bitrot_whole;
pub mod erasure_coding;
pub mod erasure_decode;
pub mod erasure_encode;
pub mod erasure_healing_common;
pub mod erasure_metadata;
pub mod erasure_metadata_utils;
pub mod erasure_utils;
pub mod format_erasure;
pub mod shard_coder;

pub use bitrot::*;
pub use bitrot_streaming::*;
pub use bitrot_whole::*;
pub use erasure_coding::*;
pub use erasure_decode::*;
pub use erasure_encode::*;
pub use erasure_healing_common::*;
pub use erasure_metadata::*;
pub use erasure_metadata_utils::*;
pub use erasure_utils::*;
pub use format_erasure::*;
pub use shard_coder::*;
