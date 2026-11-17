//! Go package `pkg`: the consumed kernel modules `net` and `env` (private).
#![allow(unused, dead_code)] #![warn(unused_must_use)]
#![warn(unused_must_use)]

pub(crate) use s3lite_kernel::domain::kernel::net;
pub(crate) use s3lite_kernel::pkg::env;
