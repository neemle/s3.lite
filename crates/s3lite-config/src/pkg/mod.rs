//! Go package `pkg`: `quick` and `console` live in this crate; the other names are consumed lower crates (private).
#![allow(unused, dead_code)] #![warn(unused_must_use)]
#![warn(unused_must_use)]

pub mod console;
pub mod quick;
pub(crate) use s3lite_kernel::domain::kernel::net;
pub(crate) use s3lite_kernel::pkg::env;
