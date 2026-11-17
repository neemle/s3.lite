//! Go package `internal/rest`. Files are glob re-exported to mimic Go's package-wide namespace.
#![allow(unused, dead_code)] #![warn(unused_must_use)]

mod client;
pub use client::*;
mod rpc_stats;
pub use rpc_stats::*;
mod log_hook;
pub use log_hook::*;
mod reqwest_transport;
