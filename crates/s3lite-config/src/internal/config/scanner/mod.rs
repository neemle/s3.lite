//! Go package `internal/config/scanner`. Files are glob re-exported to mimic Go's package-wide namespace.
#![warn(unused_must_use)]

mod help;
pub use help::*;
mod scanner;
pub use scanner::*;
