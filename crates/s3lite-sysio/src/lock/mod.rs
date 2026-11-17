//! Go package `internal/lock`. Files are glob re-exported to mimic Go's package-wide namespace.
#![allow(unused, dead_code)] #![warn(unused_must_use)]

mod lock;
pub use lock::*;
mod lock_nix;
pub use lock_nix::*;
#[cfg(test)]
mod tests;
