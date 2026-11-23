//! Local import seam of the client implementation files (std / anyhow / bytes only).
#![warn(unused_must_use)]

pub type Error = anyhow::Error;
pub(crate) type Result<T> = std::result::Result<T, Error>;

/// True for Go's io.EOF.
pub(crate) fn is_eof(error: &anyhow::Error) -> bool {
    s3lite_errkit::is_stream_end(error)
}
