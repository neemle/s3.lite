use parking_lot::Mutex as PMutex;
use base64::Engine as _;
use s3lite_ctx::Ctx;
use crate::internal::hash::sha256;
use crate::internal::hash::checksum::{
    CHECKSUM_NONE, Checksum, ChecksumType, get_content_checksum, new_checksum_with_type,
};
use crate::internal::hash::errors::{
    BadDigest, ChecksumMismatch, SHA256Mismatch, SizeMismatch, SizeTooLarge, SizeTooSmall,
};
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use std::sync::Arc;
use std::io::Read;
use tokio::io::AsyncRead;
use sha2::digest::DynDigest;
use tokio_util::sync::CancellationToken;
use crate::internal::{etag, ioutil};
use std::collections::HashMap;
use crate::internal::hash::reader::reader::Reader;
use crate::internal::hash::reader::arc_reader_io::ArcReaderIo;

/// Method forwards on the nilable `*hash.Reader` (`Option<Arc<Reader>>`), as Go calls them through the pointer.
pub trait ReaderPtr {
    fn size(&self) -> i64;
    fn actual_size(&self) -> i64;
    /// A second handle on the same shared reader, usable as `io::Reader` / `tokio::io::AsyncRead`.
    fn clone_reader(&self) -> ArcReaderIo;
}

impl ReaderPtr for Option<Arc<Reader>> {
    fn size(&self) -> i64 {
        self.as_ref().expect("nil hash.Reader").size()
    }
    fn actual_size(&self) -> i64 {
        self.as_ref().expect("nil hash.Reader").actual_size()
    }
    fn clone_reader(&self) -> ArcReaderIo {
        ArcReaderIo(self.as_ref().expect("nil hash.Reader").clone())
    }
}
