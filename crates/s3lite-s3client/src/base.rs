//! Local import seam of the client implementation files (std / anyhow / bytes only).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
pub use anyhow::{anyhow, bail};
pub use bytes::Bytes;
pub use std::collections::HashMap;
pub use std::sync::Arc;
pub use std::time::Duration;

pub type Error = anyhow::Error;
pub type Result<T> = std::result::Result<T, Error>;

/// The port's `io.Reader` trait (the readers handed to PutObject / PutObjectPart implement it).
pub use crate::vendor::io::Reader as IoReader;

/// True for Go's io.EOF.
pub fn isEOF(e: &anyhow::Error) -> bool {
    s3lite_errkit::is_stream_end(e)
}
