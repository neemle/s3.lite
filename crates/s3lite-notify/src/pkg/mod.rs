//! The reference package `pkg`: nothing lives here; the names are the consumed lower crates
//! (private).
#![warn(unused_must_use)]
#![warn(unused_must_use)]

pub(crate) use s3lite_kernel::domain::kernel::{net, url};
pub(crate) use s3lite_kernel::pkg::{env, os};
pub(crate) use s3lite_http::pkg::certs;
