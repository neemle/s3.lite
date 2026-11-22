//! s3lite-scanner: part of the services split (see spec "Services split map").
#![warn(unused_must_use)]
#![recursion_limit = "256"]

// Name environment of the core `cmd` namespace (services split).
use s3lite_types::cmd::*;
use s3lite_service_core::cmd::*;

pub mod data_scanner_metric;
pub use data_scanner_metric::*;
pub mod data_usage_cache_gen;
pub mod data_usage_utils;
pub use data_usage_utils::*;
pub mod scanner_service;
pub mod scannermetric_string;
