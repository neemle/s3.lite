//! Go package `internal/config/compress`. Files are glob re-exported to mimic Go's package-wide namespace.
#![warn(unused_must_use)]

mod compress;
pub use compress::*;
mod help;
pub use help::*;
mod legacy;
pub use legacy::*;
