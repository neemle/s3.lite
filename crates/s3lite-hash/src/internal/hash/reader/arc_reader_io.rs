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

/// Shared handle on a `hash.Reader` (Go passes the `*hash.Reader` pointer around and reads through it).
pub struct ArcReaderIo(pub Arc<Reader>);

impl std::io::Read for ArcReaderIo {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.0.read_shared(buffer)
    }
}

impl tokio::io::AsyncRead for ArcReaderIo {
    fn poll_read(self: std::pin::Pin<&mut Self>, _cx: &mut std::task::Context<'_>, buffer: &mut tokio::io::ReadBuf<'_>) -> std::task::Poll<std::io::Result<()>> {
        let this = self.get_mut();
        let n = match this.0.read_shared(buffer.initialize_unfilled()) {
            Ok(n) => n,
            Err(error) => return std::task::Poll::Ready(Err(error)),
        };
        buffer.advance(n);
        std::task::Poll::Ready(Ok(()))
    }
}
