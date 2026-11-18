//! Go package `internal/config/identity/openid`. Files are glob re-exported to mimic Go's package-wide namespace.
#![warn(unused_must_use)]

pub mod provider;
pub mod ecdsa_sha3_contrib;
pub use ecdsa_sha3_contrib::{SigningMethodES3256, SigningMethodES3384, SigningMethodES3512};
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
pub use rsa_sha3_contrib::{SigningMethodRS3256, SigningMethodRS3384, SigningMethodRS3512};
