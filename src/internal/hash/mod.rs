//! Go package `internal/hash`. Files are glob re-exported to mimic Go's package-wide namespace.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]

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
