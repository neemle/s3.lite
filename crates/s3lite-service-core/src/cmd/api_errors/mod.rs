//! PORT OF go-src/cmd/api-errors.go (2685 lines)

#![warn(unused_must_use)]

mod api_error;

pub use api_error::{get_api_error, get_api_error_response};
pub use s3lite_types::reloc::api_errors::*;
