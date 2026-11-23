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
use crate::internal::hash::reader::read_reader::{classify_read, map_read_error};
use crate::internal::hash::reader::constants::ERR_INVALID_CHECKSUM;

pub(crate) struct ReaderState {
    pub src: Box<dyn AnyReader>,
    pub bytes_read: i64,
    pub expected_min: i64,
    pub expected_max: i64,

    pub checksum: etag::ETag,
    pub content_sha256: Vec<u8>,

    // Client-provided content checksum
    pub content_hash: Checksum,
    pub content_hasher: Option<Box<dyn DynDigest + Send>>,
    pub disable_md5: bool,

    // Server side computed checksum. In some cases, like CopyObject, a new checksum
    // needs to be computed and saved on the destination object, but the client
    // does not provide it. Not calculated if client-side contentHash is set.
    pub server_side_checksum_type: ChecksumType,
    pub server_side_hasher: Option<Box<dyn DynDigest + Send>>,
    pub server_side_checksum_result: Option<Checksum>,

    // http.Header is a shared map in Go: the chunked reader fills it while the body is consumed, after AddChecksum ran.
    pub trailer: Option<std::sync::Arc<std::sync::Mutex<http::HeaderMap>>>,

    pub sha256: Option<Box<dyn DynDigest + Send>>,
}

impl ReaderState {
// The value of the content checksum's trailing header ("" while the trailer carries none).
    pub(super) fn trailer_value(&self) -> String {
        let Some(trailer) = self.trailer.as_ref() else { return String::new() };
        let trailer = trailer.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let key = self.content_hash.type_.key();
        trailer.get(key.as_str()).and_then(|value| value.to_str().ok()).unwrap_or("").to_string()
    }

pub(super) fn e_tag(&self) -> etag::ETag {
        if let Some(tag) = self.src.tagger_e_tag() {
            return tag;
        }
        etag::ETag::default()
    }

pub(super) fn add_non_trailing_checksum(&mut self, cs: Option<&Checksum>, ignore_value: bool) -> Result<()> {
        let Some(cs) = cs else { return Ok(()) };
        self.content_hash = cs.clone();
        if ignore_value {
            // Do not validate, but allow for transfer
            return Ok(());
        }

        self.content_hasher = cs.type_.hasher();
        if self.content_hasher.is_none() {
            return Err(Error::from(ERR_INVALID_CHECKSUM.clone()));
        }
        Ok(())
    }
}

impl ReaderState {
pub(super) fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let (n, is_eof, error) = classify_read(self.src.read(buffer), buffer.len());
        self.bytes_read += n as i64;
        if let Some(hasher) = self.sha256.as_mut() {
            hasher.update(&buffer[..n]);
        }
        if let Some(hasher) = self.content_hasher.as_mut() {
            hasher.update(&buffer[..n]);
        } else if let Some(hasher) = self.server_side_hasher.as_mut() {
            hasher.update(&buffer[..n]);
        }

        if is_eof {
            self.verify_at_eof()?;
        }
        if let Some(cause) = error {
            return Err(map_read_error(cause));
        }
        Ok(n)
    }

// verifyAtEOF checks the size, the content SHA256 and the content checksum once all content was read.
    fn verify_at_eof(&mut self) -> std::io::Result<()> {
        if self.expected_min > 0 && self.bytes_read < self.expected_min {
            return Err(std::io::Error::other(SizeTooSmall { want: self.expected_min, got: self.bytes_read }));
        }
        if self.expected_max > 0 && self.bytes_read > self.expected_max {
            return Err(std::io::Error::other(SizeTooLarge { want: self.expected_max, got: self.bytes_read }));
        }

        // Verify content SHA256, if set.
        if let Some(hasher) = self.sha256.as_ref() {
            let sum = hasher.box_clone().finalize().to_vec();
            if self.content_sha256 != sum {
                return Err(std::io::Error::other(SHA256Mismatch {
                    expected_sha256: hex::encode(&self.content_sha256),
                    calculated_sha256: hex::encode(&sum),
                }));
            }
        }
        if let Some(hasher) = self.content_hasher.as_ref() {
            let sum = hasher.box_clone().finalize().to_vec();
            self.verify_content_hash(&sum)?;
        } else if let Some(hasher) = self.server_side_hasher.as_ref() {
            let sum = hasher.box_clone().finalize().to_vec();
            self.server_side_checksum_result = new_checksum_with_type(self.server_side_checksum_type, &base64::engine::general_purpose::STANDARD.encode(&sum));
        }
        Ok(())
    }

// verifyContentHash compares the client provided content checksum with the computed one.
    fn verify_content_hash(&mut self, sum: &[u8]) -> std::io::Result<()> {
        if self.content_hash.type_.trailing() {
            self.load_trailing_checksum()?;
        }
        if self.content_hash.raw != sum {
            return Err(std::io::Error::other(ChecksumMismatch {
                algorithm: self.content_hash.type_.string(),
                want: self.content_hash.encoded.clone(),
                got: base64::engine::general_purpose::STANDARD.encode(sum),
            }));
        }
        Ok(())
    }

// loadTrailingChecksum reads the content checksum that was delivered in the trailer.
    fn load_trailing_checksum(&mut self) -> std::io::Result<()> {
        self.content_hash.encoded = self.trailer_value();
        let dec = base64::engine::general_purpose::STANDARD.decode(&self.content_hash.encoded);
        self.content_hash.raw = dec.unwrap_or_default();
        if self.content_hash.raw.len() == 0 {
            return Err(std::io::Error::other(ChecksumMismatch {
                algorithm: self.content_hash.type_.string(),
                got: self.content_hash.encoded.clone(),
                ..Default::default()
            }));
        }
        Ok(())
    }
}
