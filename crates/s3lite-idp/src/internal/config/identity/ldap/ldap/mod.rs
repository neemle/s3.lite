//! PORT OF go-src/internal/config/identity/ldap/ldap.go (461 lines)

#![warn(unused_must_use)]

mod user_error;
mod auth_error;
mod config_impls;
mod config_impls_bind;
mod directory;

#[cfg(test)]
mod session_tests;

pub use user_error::is_auth_error;

