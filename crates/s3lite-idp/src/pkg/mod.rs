//! The reference package `pkg`: nothing lives here; the names are the consumed lower crates
//! (private).
#![warn(unused_must_use)]
#![warn(unused_must_use)]

pub(crate) use s3lite_kernel::domain::kernel::net;
pub(crate) use s3lite_kernel::pkg::env;
pub(crate) use s3lite_ldap::pkg::{ldapv3, ldap};
pub(crate) use s3lite_policy::domain::policy;
