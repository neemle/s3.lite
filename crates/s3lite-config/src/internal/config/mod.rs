//! Go package `internal/config`, core part. Files are glob re-exported to mimic Go's package-wide namespace.
#![warn(unused_must_use)]
#![warn(unused_must_use)]

pub mod api;
pub mod batch;
pub mod compress;
pub mod drive;
pub mod heal;
pub mod ilm;
pub mod scanner;
pub mod storageclass;
mod bool_flag;
pub use bool_flag::*;
mod certs;
pub use certs::*;
mod config;
pub use config::*;
mod constants;
pub use constants::*;
mod errors_utils;
pub use errors_utils::*;
mod errors;
pub use errors::*;
mod help;
pub use help::*;
mod legacy;
pub use legacy::*;
mod server;
pub use server::*;
mod trustedproxies;
pub use trustedproxies::*;

#[cfg(test)]
mod certs_tests;
#[cfg(test)]
mod diagnostics_tests;
#[cfg(test)]
mod subsystem_tests;
#[cfg(test)]
mod values_tests;
