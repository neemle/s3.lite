//! Go package `internal/config/identity/openid/provider`. Files are glob re-exported to mimic Go's package-wide namespace.
#![allow(unused, dead_code)] #![warn(unused_must_use)]

mod keycloak;
pub use keycloak::*;
mod provider;
pub use provider::*;
