//! Go package `internal/s3select`. Files are glob re-exported to mimic Go's package-wide namespace.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]

pub mod csv;
pub mod json;
pub mod jstream;
pub mod parquet;
pub mod simdj;
pub mod sql;
mod errors;
pub use errors::*;
mod comperr;
pub use comperr::*;
pub mod xmldecode;
mod bzip2pb;
pub use bzip2pb::Bzip2Reader;
mod flate;
pub mod rawbytes;
mod zstdframe;
pub use zstdframe::ZstdReader;
mod lz4frame;
pub use lz4frame::Lz4Reader;
mod gzipreader;
pub use gzipreader::*;
mod genmessage;
pub use genmessage::*;
mod message;
pub use message::*;
mod progress;
pub use progress::*;
mod select;
pub use select::*;
mod unused_errors;
pub use unused_errors::*;
