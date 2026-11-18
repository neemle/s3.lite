//! Go package `internal/s3select`. Files are glob re-exported to mimic Go's package-wide namespace.
#![warn(unused_must_use)]

pub mod csv;
pub mod json;
pub mod jstream;
pub mod parquet;
pub(crate) mod simdj;
pub mod sql;
mod errors;
pub use errors::*;
mod comperr;
pub use comperr::*;
pub mod xmldecode;
mod bzip2pb;
pub use bzip2pb::Bzip2Reader;
mod flate;
pub(crate) mod rawbytes;
mod zstdframe;
pub use zstdframe::ZstdReader;
mod lz4frame;
pub use lz4frame::Lz4Reader;
mod gzipreader;
pub use gzipreader::*;
mod genmessage;
mod message;
pub(crate) use message::*;
mod progress;
pub use progress::*;
mod select;
pub use select::*;
pub use crate::internal::ResponseSink;
mod unused_errors;
