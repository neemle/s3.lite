//! Go package `internal/config/ilm`. Files are glob re-exported to mimic Go's package-wide namespace.
#![warn(unused_must_use)]

mod help;
pub use help::*;
mod ilm;
pub use ilm::*;
mod ilm_config;
pub use ilm_config::*;

#[cfg(test)]
mod ilm_config_tests;
