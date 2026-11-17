//! Go package `internal/net`. Files are glob re-exported to mimic Go's package-wide namespace.
#![allow(unused, dead_code)] #![warn(unused_must_use)]

mod net;
pub use net::*;
mod netdev;
pub use netdev::*;
