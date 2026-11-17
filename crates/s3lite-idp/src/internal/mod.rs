//! Go package `internal`: only `config` (identity and policy plugins) lives in this crate; the other names are the
//! consumed lower crates, visible to the moved files under their old paths and never re-exported.
#![allow(unused, dead_code)] #![warn(unused_must_use)]
#![warn(unused_must_use)]

pub mod config;
pub(crate) use s3lite_auth::auth;
pub(crate) use s3lite_auth::jwt_v4;
pub(crate) use s3lite_kernel::domain::kernel::arn;
pub(crate) use s3lite_logger::internal::logger;
pub(crate) use s3lite_admin_types as admin_types;
pub(crate) use crate::pkg;
