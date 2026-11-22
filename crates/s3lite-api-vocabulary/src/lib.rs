//! s3lite-api-vocabulary: part of the services split (see spec "Services split map").
#![warn(unused_must_use)]
#![recursion_limit = "256"]

// Name environment of the core `cmd` namespace (services split).
use s3lite_types::reloc::usage::*;

mod admin_handler_utils;
pub use admin_handler_utils::*;
mod api_datatypes;
pub use api_datatypes::*;
mod api_utils;
pub use api_utils::*;
mod handler_api;
pub use handler_api::*;
mod http_stats;
pub use http_stats::*;
mod veeam_sos_api;
