//! Go package `internal/config`: the identity (OpenID, LDAP, AuthN plugin, TLS) and policy (OPA, AuthZ plugin)
//! sub-systems. The configuration core they build on lives in `s3lite-config` and is visible here (privately) under
//! its old `crate::internal::config::...` paths.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
#![warn(unused_must_use)]

pub(crate) use s3lite_config::internal::config::*;

pub mod identity;
pub mod policy;
