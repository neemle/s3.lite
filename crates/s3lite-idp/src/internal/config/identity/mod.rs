//! Go package `internal/config/identity`. Files are glob re-exported to mimic Go's package-wide namespace.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]

pub mod ldap;
pub mod openid;
pub mod plugin;
pub mod tls;

/// An identity provider configuration that does not exist (OpenID and LDAP report it the same way).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
#[error("provider configuration not found")]
pub struct ProviderConfigNotFound;
