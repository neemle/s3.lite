//! Go package `pkg`: nothing lives here; the names are the consumed lower crates (private).
#![allow(unused, dead_code)] #![warn(unused_must_use)]
#![warn(unused_must_use)]

pub(crate) use s3lite_kernel::domain::kernel::{net, url, workers};
pub(crate) use s3lite_kernel::pkg::{env, os};
pub(crate) use s3lite_http::pkg::certs;
