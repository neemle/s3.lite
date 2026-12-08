//! Go package `internal/s3select`. Files are glob re-exported (crate-wide) to mimic Go's package-wide namespace; the
//! public contract is the explicit list at the end.
#![warn(unused_must_use)]

pub(crate) mod csv;
pub(crate) mod json;
pub(crate) mod jstream;
pub(crate) mod parquet;
pub(crate) mod sql;
mod errors;
pub(crate) use errors::*;
mod comperr;
#[cfg(test)]
pub(crate) use comperr::*;
pub(crate) mod xmldecode;
mod bzip2pb;
#[cfg(test)]
use bzip2pb::Bzip2Reader;
mod flate;
pub(crate) mod rawbytes;
mod zstdframe;
#[cfg(test)]
use zstdframe::ZstdReader;
mod lz4frame;
#[cfg(test)]
use lz4frame::Lz4Reader;
mod gzipreader;
#[cfg(test)]
pub(crate) use gzipreader::*;
mod message;
mod progress;
#[cfg(test)]
pub(crate) use progress::*;
mod select;
pub(crate) use select::*;

pub use crate::internal::ResponseSink;
pub use errors::{as_select_error, RuntimeFault};
pub use select::{new_object_read_seek_closer, new_s3_select, ObjectReadSeekCloser, S3Select, SelectRequest, SubS3Select, PARQUET_SUPPORT};

#[cfg(test)]
mod codec_robustness_tests;
#[cfg(test)]
mod codecs_reference_tests;
#[cfg(test)]
mod flate_corner_tests;
#[cfg(test)]
mod gzip_extra_field_tests;
#[cfg(test)]
mod input_reader_tests;
#[cfg(test)]
mod lz4_corner_tests;
#[cfg(test)]
mod rawbytes_tests;
#[cfg(test)]
mod s2_input_tests;
#[cfg(test)]
mod zstd_corner_tests;
