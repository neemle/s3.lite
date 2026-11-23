//! s3lite-object-support: part of the services split (see spec "Services split map").
#![warn(unused_must_use)]
#![recursion_limit = "256"]

// Name environment of the core `cmd` namespace (services split).
use base64::Engine as _;
use s3lite_service_core::cmd::*;

mod object_api_common;
pub use object_api_common::*;
mod object_api_input_checks;
mod object_api_options;
pub use object_api_options::*;
mod object_api_utils;
pub use object_api_utils::*;
