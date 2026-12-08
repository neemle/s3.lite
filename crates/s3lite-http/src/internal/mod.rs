//! The reference package `internal`: `http`, `rest` and `handlers` live in this crate; the other names
//! are the consumed lower crates, visible to the moved files under their old paths and never re-exported.
#![warn(unused_must_use)]
#![warn(unused_must_use)]

pub mod handlers;
pub mod http;
pub mod rest;
pub(crate) use s3lite_config::internal::config;
pub(crate) use s3lite_kernel::internal::ioutil;
