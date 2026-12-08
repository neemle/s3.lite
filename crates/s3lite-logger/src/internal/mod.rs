//! The reference package `internal`: `logger` and `store` live in this crate; the other names are the consumed
//! lower crates, visible to the moved files under their old paths and never re-exported.
#![warn(unused_must_use)]
#![warn(unused_must_use)]

pub mod logger;
pub mod store;
pub(crate) use s3lite_auth::auth;
pub(crate) use s3lite_kernel::domain::kernel::color;
pub(crate) use s3lite_kernel::internal::ioutil;
