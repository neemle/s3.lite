//! Go package `internal/config/identity/ldap`. Files are glob re-exported to mimic Go's package-wide namespace.
#![allow(unused, dead_code)] #![warn(unused_must_use)]

mod config;
pub use config::*;
mod help;
pub use help::*;
mod ldap;
pub use ldap::*;
mod legacy;
pub use legacy::*;
