//! The reference package `internal`: only `config` lives in this crate; the other names are the consumed lower crates,
//! visible to the moved files under their old paths and never re-exported.
#![warn(unused_must_use)]
#![warn(unused_must_use)]

pub mod config;
pub(crate) use s3lite_kernel::domain::kernel::color;
