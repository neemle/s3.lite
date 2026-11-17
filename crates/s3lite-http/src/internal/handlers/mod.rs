//! Go package `internal/handlers`. Files are glob re-exported to mimic Go's package-wide namespace.
#![allow(unused, dead_code)] #![warn(unused_must_use)]

mod forwarder;
pub use forwarder::*;
mod proxy;
pub use proxy::*;
