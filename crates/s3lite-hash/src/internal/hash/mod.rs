//! Files are glob re-exported into one namespace.
#![warn(unused_must_use)]

pub mod sha256;
mod checksum;
pub use checksum::*;
mod crc;
pub use crc::*;
mod errors;
pub use errors::*;
mod reader;
pub use reader::*;
