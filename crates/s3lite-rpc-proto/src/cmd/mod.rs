//! Layered `cmd` namespace of this crate (technique E3 of the workspace split plan): the Go package `cmd` is one
//! namespace, so the moved stems keep their `use super::*;` and find the names of the lower crates here, exactly as
//! they found them in the monolith.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]

// Names that the stems of this crate used to get from sibling stems of `cmd` (private `use`: visible to the child
// modules through their `use super::*`, not re-exported).
use s3lite_gostd::vendor::msgp;
use s3lite_kernel::domain::kernel::objnames::{sysReservedBucketPath, SlashSeparator};

pub mod auth_token_error;
pub mod lock_rest_server_common;
pub mod peer_s3_common;
pub mod peer_rest_common;
pub mod storage_rest_common;
pub mod storage_rest_common_gen;

pub use auth_token_error::*;
pub use lock_rest_server_common::*;
pub use peer_s3_common::*;
pub use peer_rest_common::*;
pub use storage_rest_common::*;
pub use storage_rest_common_gen::*;
