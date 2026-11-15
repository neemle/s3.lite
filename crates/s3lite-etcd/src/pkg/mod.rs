//! Go package `pkg`: only `etcd` lives in this crate; `net` is the consumed kernel module (private).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
#![warn(unused_must_use)]

pub mod etcd;
pub(crate) use s3lite_kernel::domain::kernel::net;
pub(crate) use s3lite_kernel::pkg::env;
