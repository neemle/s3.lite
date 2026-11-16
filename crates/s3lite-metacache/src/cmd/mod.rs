//! Layered `cmd` namespace of this crate (technique E3 of the workspace split plan): the Go package `cmd` is one
//! namespace, so the moved stems keep their `use super::*;` and find the names of the lower crates here, exactly as
//! they found them in the monolith.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]

// Names the stems of this crate used to get from sibling stems of `cmd` that live in lower crates (private `use`:
// visible to the child modules through their `use super::*`, not re-exported).
use s3lite_ports::cmd::*;
use s3lite_types::cmd::*;
use s3lite_types::domain::types::*;
use s3lite_types::reloc::{
    api_errors::*, api_shapes::*, erasure::*, hostnet::*, iam::*, ilm::*, layout::*, locking::*, misc::*, readers::*,
    replication::*, reserved::*, usage::*, usage_cache::*, xl_consts::*,
};
use s3lite_gostd::vendor::msgp;
use s3lite_kernel::domain::kernel::hostaddr::*;
use s3lite_kernel::domain::kernel::miscutil::*;
use s3lite_kernel::domain::kernel::objnames::*;
use s3lite_kernel::domain::kernel::pathjoin::pathJoin;

use crate::host::{DefaultMetacacheHost, DeleteAllSupport, MetacacheHost};
use s3lite_kernel::domain::kernel::global_context::GlobalContext;
use support::*;
use crate::peer::MetacachePeerRef;

mod support;
pub mod metacache;
pub mod metacache_bucket;
pub mod metacache_entries;
pub mod metacache_gen;
pub mod metacache_manager;
pub mod metacache_marker;
pub mod metacache_set;
pub mod metacache_set_gen;
pub mod metacache_stream;

pub use metacache::*;
pub use metacache_bucket::*;
pub use metacache_entries::*;
pub use metacache_gen::*;
pub use metacache_manager::*;
pub use metacache_marker::*;
pub use metacache_set::*;
pub use metacache_set_gen::*;
pub use metacache_stream::*;
