//! s3lite-bucket-rules (rank R4): placeholder contract, filled in below.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)]
#![warn(unused_must_use)]

pub(crate) use s3lite_gostd::vendor;
pub(crate) use s3lite_s3client as s3_client;
pub(crate) mod pkg {
    pub use s3lite_kernel::domain::kernel::wildcard;
    pub use s3lite_kernel::pkg::env;
}
mod prelude;

pub mod domain;
pub mod internal;
