#![allow(unused, dead_code)] #![warn(unused_must_use)]
//! Vendor namespace of the services: the Go-stdlib/SDK mimic modules live in `s3lite-gostd`; the console family stays in
//! the root crate (it is an inbound adapter).
pub use s3lite_gostd::vendor::*;
pub use s3lite_s3select::vendor::{parquetgo, participle, simdjson};
