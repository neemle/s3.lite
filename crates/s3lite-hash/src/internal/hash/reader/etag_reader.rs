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
use crate::internal::hash::reader::read_reader::read_blocking;

// etag.NewReader(..) result as a hash.AnyReader (always a Tagger).
pub struct EtagReader(pub etag::Reader);

impl Read for EtagReader {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        read_blocking(&mut self.0, buffer)
    }
}

impl AnyReader for EtagReader {
    fn is_tagger(&self) -> bool {
        true
    }
    fn tagger_e_tag(&self) -> Option<etag::ETag> {
        Some(etag::Tagger::e_tag(&self.0))
    }
}
