//! The reference package `internal/config`: only the `dns` and `etcd` sub-trees live in this crate; every other
//! name is the configuration core of `s3lite-config`, visible to the moved files under the old paths and never
//! re-exported.
#![warn(unused_must_use)]
#![warn(unused_must_use)]

pub mod dns;
pub mod etcd;
pub(crate) use s3lite_config::internal::config::*;
