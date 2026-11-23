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
use crate::internal::hash::reader::read_reader::read_blocking;

// AsyncRead -> io.Reader
pub struct SyncAdapter<T: tokio::io::AsyncRead + Send + Unpin>(pub T);

impl<T: tokio::io::AsyncRead + Send + Unpin> Read for SyncAdapter<T> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        read_blocking(&mut self.0, buffer)
    }
}
