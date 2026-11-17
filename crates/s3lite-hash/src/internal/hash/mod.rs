//! Go package `internal/hash`. Files are glob re-exported to mimic Go's package-wide namespace.
#![allow(unused, dead_code)] #![warn(unused_must_use)]

pub mod sha256;
mod checker;
pub use checker::*;
mod checksum;
pub use checksum::*;
mod crc;
pub use crc::*;
mod errors;
pub use errors::*;
mod reader;
pub use reader::*;
