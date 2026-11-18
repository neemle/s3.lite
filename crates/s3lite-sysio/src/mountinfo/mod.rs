//! Go package `internal/mountinfo`. Files are glob re-exported to mimic Go's package-wide namespace.
#![warn(unused_must_use)]

mod mountinfo;
pub(crate) use mountinfo::*;
mod mountinfo_linux;
pub use mountinfo_linux::*;
#[cfg(test)]
mod tests;
