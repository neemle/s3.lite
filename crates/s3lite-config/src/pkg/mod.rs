//! Go package `pkg`: `quick` and `console` live in this crate; the other names are consumed lower crates (private).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
#![warn(unused_must_use)]

pub mod console;
pub mod quick;
pub(crate) use s3lite_kernel::domain::kernel::{net, time};
pub(crate) use s3lite_kernel::pkg::env;
