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
use crate::internal::hash::reader::any_reader::AnyReader;

// A shared handle to a single src, as Go happily aliases the same reader in two wrappers.
pub(crate) struct SharedAny(pub Arc<PMutex<Box<dyn AnyReader>>>);

impl Read for SharedAny {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.0.lock().read(buffer)
    }
}

impl etag::Tagger for SharedAny {
    fn e_tag(&self) -> etag::ETag {
        self.0.lock().tagger_e_tag().unwrap_or(etag::ETag(Vec::new()))
    }
}
