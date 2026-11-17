//! Go package `internal/mcontext`. Files are glob re-exported to mimic Go's package-wide namespace.
#![warn(unused_must_use)]

mod ctxt;
pub use ctxt::*;
