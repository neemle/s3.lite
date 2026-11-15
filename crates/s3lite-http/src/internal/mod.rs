//! Go package `internal`: `http`, `rest`, `mcontext`, `handlers` and `deadlineconn` live in this crate; the other names
//! are the consumed lower crates, visible to the moved files under their old paths and never re-exported.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
#![warn(unused_must_use)]

pub mod deadlineconn;
pub mod handlers;
pub mod http;
pub mod mcontext;
pub mod rest;
pub(crate) use s3lite_config::internal::config;
pub(crate) use s3lite_kernel::domain::kernel::bpool;
pub(crate) use s3lite_kernel::internal::ioutil;
