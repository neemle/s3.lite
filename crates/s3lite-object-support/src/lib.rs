//! s3lite-object-support: part of the services split (see spec "Services split map").
#![warn(unused_must_use)]
#![recursion_limit = "256"]

pub mod encryption_v1;
pub use encryption_v1::*;
pub mod lowered;
pub use lowered::*;
pub mod object_api_common;
pub use object_api_common::*;
pub mod object_api_input_checks;
pub use object_api_input_checks::*;
pub mod object_api_options;
pub use object_api_options::*;
pub mod object_api_utils;
pub use object_api_utils::*;
