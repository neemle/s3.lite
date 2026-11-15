//! Go package `pkg`: nothing lives here; the names are the consumed lower crates (private).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
#![warn(unused_must_use)]

pub(crate) use s3lite_kernel::domain::kernel::{net, time};
pub(crate) use s3lite_kernel::pkg::env;
pub(crate) use s3lite_ldap::pkg::{go_ldap, ldap};
pub(crate) use s3lite_policy::domain::policy;
