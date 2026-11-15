//! Go package `internal`: only `logger` (the sink half) lives in this crate; the other names are the consumed lower
//! crates, visible to the moved files under their old paths and never re-exported.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
#![warn(unused_must_use)]

pub mod logger;
pub(crate) use s3lite_config::internal::config;
pub(crate) use s3lite_kernel::domain::kernel::{color, once};
pub(crate) use s3lite_kernel::internal::ioutil;
pub(crate) use s3lite_logger::internal::store;
