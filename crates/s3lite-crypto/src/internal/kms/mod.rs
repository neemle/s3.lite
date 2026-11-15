//! Go package `internal/kms`. Files are glob re-exported to mimic Go's package-wide namespace.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]

mod config;
pub use config::*;
/// `conn` is the connection trait of the KMS implementations (also exported as `Kms`); the module is public so the trait
/// stays nameable as `kms::conn::conn`.
pub mod conn;
pub use conn::*;
pub use conn::conn as Kms;
mod context;
pub use context::*;
mod errors;
pub use errors::*;
mod kes;
pub use kes::*;
mod kms;
pub use kms::*;
mod secret_key;
pub use secret_key::*;
mod stub;
pub use stub::*;
