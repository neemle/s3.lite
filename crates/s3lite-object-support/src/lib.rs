//! s3lite-object-support: part of the services split (see spec "Services split map").
#![warn(unused_must_use)]
#![recursion_limit = "256"]

// Name environment of the core `cmd` namespace (services split).
use s3lite_types::cmd::*;
use s3lite_ports::cmd::*;
use s3lite_xl_storage::cmd::*;
use s3lite_erasure::cmd::*;
use s3lite_types::reloc::{
    misc::*, readers::*, reserved::*,
};
use s3lite_kernel::domain::kernel::objnames::*;
use s3lite_service_core::cmd::*;

pub mod object_api_common;
pub use object_api_common::*;
pub mod object_api_input_checks;
pub mod object_api_options;
pub use object_api_options::*;
pub mod object_api_utils;
pub use object_api_utils::*;
