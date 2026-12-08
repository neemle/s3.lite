//! The reference package `pkg`: the consumed kernel modules `net` and `env` (private).
#![warn(unused_must_use)]
#![warn(unused_must_use)]

pub(crate) use s3lite_kernel::domain::kernel::net;
pub(crate) use s3lite_kernel::pkg::env;
