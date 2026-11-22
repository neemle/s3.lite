//! s3lite-api-vocabulary: part of the services split (see spec "Services split map").
#![warn(unused_must_use)]
#![recursion_limit = "256"]

pub mod admin_handler_utils;
pub use admin_handler_utils::*;
pub mod api_datatypes;
pub use api_datatypes::*;
pub mod api_errors;
pub use api_errors::*;
pub mod api_headers;
pub use api_headers::*;
pub mod api_utils;
pub use api_utils::*;
pub mod handler_api;
pub use handler_api::*;
pub mod handler_utils;
pub use handler_utils::*;
pub mod http_stats;
pub use http_stats::*;
pub mod lowered;
pub use lowered::*;
pub mod shared_with_handlers;
pub use shared_with_handlers::*;
pub mod veeam_sos_api;
pub use veeam_sos_api::*;
