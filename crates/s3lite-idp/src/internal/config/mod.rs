//! The reference package `internal/config`: the identity (OpenID, LDAP, AuthN plugin, TLS) and policy (OPA, AuthZ
//! plugin) sub-systems. The configuration core they build on lives in `s3lite-config` and is visible here
//! (privately) under its old `crate::internal::config::...` paths.
#![warn(unused_must_use)]
#![warn(unused_must_use)]

pub(crate) use s3lite_config::internal::config::*;

pub(crate) mod endpoint;
pub mod identity;
pub mod policy;

#[cfg(test)]
#[path = "settings_tests.rs"]
pub(crate) mod settings_tests;
