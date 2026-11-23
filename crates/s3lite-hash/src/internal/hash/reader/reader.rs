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
use crate::internal::hash::reader::plain_reader::PlainReader;
use crate::internal::hash::reader::reader_state::ReaderState;
use crate::internal::hash::reader::constants::ERR_INVALID_CHECKSUM;

// A Reader wraps an io.Reader and computes the MD5 checksum
// of the read content as ETag. Optionally, it also computes
// the SHA256 checksum of the content.
//
// If the reference values for the ETag and content SHA26
// are not empty then it will check whether the computed
// match the reference values.
//
// Go shares the `*Reader` between goroutines and mutates it through the pointer. Here the mutable state lives in
// `ReaderState` behind a mutex, so a shared `Arc<Reader>` is read and configured through `&self` methods; the lock is
// only ever held across plain synchronous reads (never across an `.await`).
pub struct Reader {
    pub(super) size: i64,
    pub(super) actual_size: i64,
    pub(super) state: PMutex<ReaderState>,
}

impl Reader {
// SetExpectedMin set expected minimum data expected from reader
    pub fn set_expected_min(&self, expected_min: i64) {
        self.state.lock().expected_min = expected_min;
    }

// SetExpectedMax set expected max data expected from reader
    pub fn set_expected_max(&self, expected_max: i64) {
        self.state.lock().expected_max = expected_max;
    }

// AddChecksum will add checksum checks as specified in
    // https://docs.aws.amazon.com/AmazonS3/latest/userguide/checking-object-integrity.html
    // Returns ErrInvalidChecksum if a problem with the checksum is found.
    // `headers` are the request headers; `trailer` is the (shared) trailing header map the chunked reader fills while
    // the body is consumed, read once the stream is at EOF.
    pub fn add_checksum(&self, headers: &http::HeaderMap, trailer: Option<std::sync::Arc<std::sync::Mutex<http::HeaderMap>>>, ignore_value: bool) -> Result<()> {
        let cs = match get_content_checksum(headers) {
            Err(_) => return Err(Error::from(ERR_INVALID_CHECKSUM.clone())),
            Ok(None) => return Ok(()),
            Ok(Some(cs)) => cs,
        };
        let mut st = self.state.lock();
        st.content_hash = cs.clone();
        if cs.type_.trailing() {
            // r.trailer = req.Trailer
            st.trailer = trailer;
        }
        st.add_non_trailing_checksum(Some(&cs), ignore_value)
    }

// AddChecksumNoTrailer will add checksum checks as specified in
    // https://docs.aws.amazon.com/AmazonS3/latest/userguide/checking-object-integrity.html
    // Returns ErrInvalidChecksum if a problem with the checksum is found.
    pub fn add_checksum_no_trailer(&self, headers: &http::HeaderMap, ignore_value: bool) -> Result<()> {
        let cs = match get_content_checksum(headers) {
            Err(_) => return Err(Error::from(ERR_INVALID_CHECKSUM.clone())),
            Ok(None) => return Ok(()),
            Ok(Some(cs)) => cs,
        };
        let mut st = self.state.lock();
        st.content_hash = cs.clone();
        st.add_non_trailing_checksum(Some(&cs), ignore_value)
    }

// AddNonTrailingChecksum will add a checksum to the reader.
    // The checksum cannot be trailing.
    pub fn add_non_trailing_checksum(&self, cs: Option<&Checksum>, ignore_value: bool) -> Result<()> {
        self.state.lock().add_non_trailing_checksum(cs, ignore_value)
    }

// AddServerSideChecksumHasher adds a new hasher for computing the server-side checksum.
    pub fn add_server_side_checksum_hasher(&self, checksum_type: ChecksumType) {
        let Some(hasher) = checksum_type.hasher() else { return };
        let mut st = self.state.lock();
        st.server_side_hasher = Some(hasher);
        st.server_side_checksum_type = checksum_type;
    }

// ServerSideChecksumType is the type of the server side computed checksum (ChecksumNone when there is none).
    pub fn server_side_checksum_type(&self) -> ChecksumType {
        self.state.lock().server_side_checksum_type
    }

// ServerSideChecksumResult is the server side computed checksum, available once the stream was read to EOF.
    pub fn server_side_checksum_result(&self) -> Option<Checksum> {
        self.state.lock().server_side_checksum_result.clone()
    }

// Size returns the absolute number of bytes the Reader
    // will return during reading. It returns -1 for unlimited
    // data.
    pub fn size(&self) -> i64 {
        self.size
    }

// ActualSize returns the pre-modified size of the object.
    // DecompressedSize - For compressed objects.
    pub fn actual_size(&self) -> i64 {
        self.actual_size
    }

// ETag returns the ETag computed by an underlying etag.Tagger.
    // If the underlying io.Reader does not implement etag.Tagger
    // it returns nil.
    pub fn e_tag(&self) -> etag::ETag {
        self.state.lock().e_tag()
    }

// MD5Current returns the MD5 checksum of the content
    // that has been read so far.
    //
    // Calling MD5Current again after reading more data may
    // result in a different checksum.
    pub fn md5_current(&self) -> Vec<u8> {
        let st = self.state.lock();
        if st.disable_md5 {
            return st.checksum.0.clone();
        }
        st.e_tag().0
    }

// SHA256 returns the SHA256 checksum set as reference value.
    //
    // It corresponds to the checksum that is expected and
    // not the actual SHA256 checksum of the content.
    pub fn sha256(&self) -> Vec<u8> {
        self.state.lock().content_sha256.clone()
    }

// SHA256HexString returns a hex representation of the SHA256.
    pub fn sha256_hex_string(&self) -> String {
        hex::encode(&self.state.lock().content_sha256)
    }

// ContentCRCType returns the content checksum type.
    pub fn content_crc_type(&self) -> ChecksumType {
        self.state.lock().content_hash.type_
    }

// ContentCRC returns the content crc if set.
    pub fn content_crc(&self) -> Option<HashMap<String, String>> {
        let st = self.state.lock();
        if st.content_hash.type_ == CHECKSUM_NONE || !st.content_hash.valid() {
            return None;
        }
        if st.content_hash.type_.trailing() {
            let trailer = st.trailer_value();
            return Some(HashMap::from([(st.content_hash.type_.string(), trailer)]));
        }
        Some(HashMap::from([(st.content_hash.type_.string(), st.content_hash.encoded.clone())]))
    }

// Checksum returns the content checksum if set.
    pub fn checksum(&self) -> Option<Checksum> {
        let st = self.state.lock();
        if !st.content_hash.type_.is_set() || !st.content_hash.valid() {
            return None;
        }
        Some(st.content_hash.clone())
    }

// io.Reader.Read through the shared pointer: the reader state is locked for the duration of the (plain,
    // synchronous) read, which serializes concurrent users the way callers of Go's *Reader are expected to.
    pub fn read_shared(&self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let mut guard = self.state.lock();
        guard.read(buffer)
    }
}

impl Read for Reader {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.state.get_mut().read(buffer)
    }
}

// Reads through a shared reference (like `&File`), see `Reader::read_shared`.
impl Read for &Reader {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.read_shared(buffer)
    }
}

impl AnyReader for Reader {
    fn take_hash_reader(&mut self) -> Option<Reader> {
        let empty: Box<dyn AnyReader> = Box::new(PlainReader(Box::new(std::io::empty())));
        let st = self.state.get_mut();
        Some(Reader {
            size: self.size,
            actual_size: self.actual_size,
            state: PMutex::new(ReaderState {
                src: std::mem::replace(&mut st.src, empty),
                bytes_read: st.bytes_read,
                expected_min: st.expected_min,
                expected_max: st.expected_max,
                checksum: std::mem::replace(&mut st.checksum, etag::ETag(Vec::new())),
                content_sha256: std::mem::take(&mut st.content_sha256),
                content_hash: std::mem::take(&mut st.content_hash),
                content_hasher: st.content_hasher.take(),
                disable_md5: st.disable_md5,
                server_side_checksum_type: st.server_side_checksum_type,
                server_side_hasher: st.server_side_hasher.take(),
                server_side_checksum_result: st.server_side_checksum_result.take(),
                trailer: st.trailer.take(),
                sha256: st.sha256.take(),
            }),
        })
    }
}
