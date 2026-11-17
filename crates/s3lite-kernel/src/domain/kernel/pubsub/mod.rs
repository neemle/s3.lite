//! Go package `internal/pubsub`. Files are glob re-exported to mimic Go's package-wide namespace.
#![allow(unused, dead_code)] #![warn(unused_must_use)]

mod mask;
pub use mask::*;
mod pubsub;
pub use pubsub::*;
