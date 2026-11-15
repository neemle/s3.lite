//! Go package `internal/rest`. Files are glob re-exported to mimic Go's package-wide namespace.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]

mod client;
pub use client::*;
mod rpc_stats;
pub use rpc_stats::*;
mod log_hook;
pub use log_hook::*;
mod reqwest_transport;
