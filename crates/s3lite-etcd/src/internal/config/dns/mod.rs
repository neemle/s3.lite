//! Go package `internal/config/dns`. Files are glob re-exported to mimic Go's package-wide namespace.
#![warn(unused_must_use)]

mod dns_path;
pub use dns_path::*;
mod etcd_dns;
pub use etcd_dns::*;
mod operator_dns;
pub use operator_dns::*;
mod store;
pub use store::*;
mod types;
pub use types::*;

#[cfg(test)]
mod core_dns_tests;
