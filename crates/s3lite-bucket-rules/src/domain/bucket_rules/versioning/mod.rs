//! Files are glob re-exported into one namespace.
#![warn(unused_must_use)]

mod error;
pub use error::*;
mod versioning;
pub use versioning::*;

#[cfg(test)]
mod versioning_tests;
