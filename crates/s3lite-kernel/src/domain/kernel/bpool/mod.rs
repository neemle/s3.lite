//! Go package `internal/bpool`. Files are glob re-exported to mimic Go's package-wide namespace.
#![warn(unused_must_use)]

mod bpool;
pub use bpool::*;
mod pool;
pub use pool::*;

#[cfg(test)]
mod tests;
