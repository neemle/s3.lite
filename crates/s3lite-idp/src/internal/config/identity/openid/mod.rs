//! Go package `internal/config/identity/openid`. Files are glob re-exported to mimic Go's package-wide namespace.
#![allow(unused, dead_code)] #![warn(unused_must_use)]

pub mod provider;
pub mod ecdsa_sha3_contrib;
pub use ecdsa_sha3_contrib::*;
mod help;
pub use help::*;
mod jwks;
pub use jwks::*;
mod jwt;
pub use jwt::*;
mod openid;
pub use openid::*;
mod providercfg;
pub use providercfg::*;
pub mod rsa_sha3_contrib;
pub use rsa_sha3_contrib::*;
