//! Vendor namespace of this crate: the Go-stdlib shims come from `s3lite-gostd`, the three engines the S3 Select
//! SQL front end and the Parquet/JSON readers are built on live here.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
#![warn(unused_must_use)]

pub use s3lite_gostd::vendor::*;
#[cfg(feature = "parquet")]
pub mod parquetgo;
pub mod csvparser;
pub mod participle;
pub mod simdjson;
pub mod time;
