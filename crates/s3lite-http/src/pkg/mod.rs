//! Go package `pkg`: `certs` lives in this crate; the other names are consumed lower crates (private).
#![allow(unused, dead_code)] #![warn(unused_must_use)]
#![warn(unused_must_use)]

pub mod certs;
pub(crate) use s3lite_kernel::domain::kernel::net;
pub(crate) use s3lite_kernel::pkg::env;
