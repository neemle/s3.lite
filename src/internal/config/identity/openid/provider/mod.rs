//! Go package `internal/config/identity/openid/provider`. Files are glob re-exported to mimic Go's package-wide namespace.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)]

mod keycloak;
pub use keycloak::*;
mod provider;
pub use provider::*;
