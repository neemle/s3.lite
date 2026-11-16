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
use s3lite_gostd::vendor::msgp;
use s3lite_kernel::domain::kernel::hostaddr::*;
use s3lite_kernel::domain::kernel::miscutil::*;
use s3lite_kernel::domain::kernel::objnames::*;
use s3lite_kernel::domain::kernel::pathjoin::pathJoin;

pub mod background_newdisks_heal_ops_gen;
pub mod engine_vocab;
pub mod healing_tracker;
pub mod iam_cache;
pub mod local_drives;
pub mod object_api_interface;
pub mod object_api_interface_gen;
pub mod object_options_impls;
pub mod storage_interface;
pub mod warm_backend;

pub use background_newdisks_heal_ops_gen::*;
pub use engine_vocab::*;
pub use healing_tracker::*;
pub use iam_cache::*;
pub use local_drives::*;
pub use object_options_impls::*;
pub use object_api_interface::*;
pub use object_api_interface_gen::*;
pub use storage_interface::*;
pub use warm_backend::*;
