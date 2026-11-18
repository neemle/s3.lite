//! PORT OF go-src/internal/etag/reader.go (198 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use md5::Digest;
use std::pin::Pin;
use std::task::{Context, Poll};
use tokio::io::{AsyncRead, ReadBuf};
use tokio_util::sync::CancellationToken;

// io.Reader -> AsyncRead
pub type IoReader = Box<dyn AsyncRead + Send + Unpin>;

// Tagger is the interface that wraps the basic ETag method.
pub trait Tagger {
    fn e_tag(&self) -> ETag;
}

// hash.Hash (the subset used here)
pub trait Hash: Send {
    fn write_from(&mut self, bytes: &[u8]) -> usize;
    fn sum(&self, bytes: Vec<u8>) -> Vec<u8>;
    fn reset(&mut self);
    fn size(&self) -> usize;
    fn block_size(&self) -> usize;
}

// crypto/md5 as hash.Hash
impl Hash for md5::Md5 {
    fn write_from(&mut self, bytes: &[u8]) -> usize {
        self.update(bytes);
        bytes.len()
    }
    fn sum(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut bytes = bytes;
        bytes.extend_from_slice(&self.clone().finalize());
        bytes
    }
    fn reset(&mut self) {
        Digest::reset(self);
    }
    fn size(&self) -> usize {
        16
    }
    fn block_size(&self) -> usize {
        64
    }
}

pub struct WrapReader {
    pub reader: IoReader,
    pub tagger: Option<Arc<dyn Tagger + Send + Sync>>,
}

// var _ Tagger = wrapReader{} // compiler check

// ETag returns the ETag of the underlying Tagger.
impl Tagger for WrapReader {
    fn e_tag(&self) -> ETag {
        self.tagger.as_ref().map_or_else(|| ETag(Vec::new()), |tagger| tagger.e_tag())
    }
}

impl AsyncRead for WrapReader {
    fn poll_read(self: Pin<&mut Self>, cx: &mut Context<'_>, buffer: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.get_mut().reader).poll_read(cx, buffer)
    }
}

// Wrap returns an io.Reader that reads from the wrapped
// io.Reader and implements the Tagger interaface.
//
// If content implements Tagger then the returned Reader
// returns ETag of the content. Otherwise, it returns
// nil as ETag.
//
// Wrap provides an adapter for io.Reader implementations
// that don't implement the Tagger interface.
// It is mainly used to provide a high-level io.Reader
// access to the ETag computed by a low-level io.Reader:
//
//	content := etag.NewReader(r.Body, nil)
//
//	compressedContent := Compress(content)
//	encryptedContent := Encrypt(compressedContent)
//
//	// Now, we need an io.Reader that can access
//	// the ETag computed over the content.
//	reader := etag.Wrap(encryptedContent, content)
// TODO(port): Go does `content.(Tagger)` on an io.Reader; Rust cannot downcast, so the caller passes the Tagger (if any) explicitly.
pub fn wrap(wrapped: IoReader, content: Option<Arc<dyn Tagger + Send + Sync>>) -> WrapReader {
    if let Some(tagger) = content {
        return WrapReader {
            reader: wrapped,
            tagger: Some(tagger),
        };
    }
    WrapReader {
        reader: wrapped,
        tagger: None,
    }
}

// A Reader wraps an io.Reader and computes the
// MD5 checksum of the read content as ETag.
//
// Optionally, a Reader can also verify that
// the computed ETag matches an expected value.
// Therefore, it compares both ETags once the
// underlying io.Reader returns io.EOF.
// If the computed ETag does not match the
// expected ETag then Read returns a VerifyError.
//
// Reader implements the Tagger interface.
pub struct Reader {
    src: IoReader,

    md5: Box<dyn Hash>,
    checksum: ETag,

    read_n: i64,
}

// NewReader returns a new Reader that computes the
// MD5 checksum of the content read from r as ETag.
//
// If the provided etag is not nil the returned
// Reader compares the etag with the computed
// MD5 sum once the r returns io.EOF.
pub fn new_reader(_ctx: CancellationToken, reader: IoReader, etag: ETag, force_md5: &[u8]) -> Reader {
    // TODO(port): `if er, ok := r.(*Reader); ok { if er.readN == 0 && Equal(etag, er.checksum) { return er } }`
    // needs a downcast of the boxed reader; skipped (pure optimization).
    if force_md5.len() != 0 {
        return Reader {
            src: reader,
            md5: Box::new(new_uuid_hash(force_md5.to_vec())),
            checksum: etag,
            read_n: 0,
        };
    }
    Reader {
        src: reader,
        md5: Box::new(md5::Md5::new()),
        checksum: etag,
        read_n: 0,
    }
}

// Read reads up to len(p) bytes from the underlying
// io.Reader as specified by the io.Reader interface.
impl AsyncRead for Reader {
    fn poll_read(self: Pin<&mut Self>, cx: &mut Context<'_>, buffer: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        let reader = self.get_mut();
        let before = buffer.filled().len();
        let rem = buffer.remaining();
        std::task::ready!(Pin::new(&mut reader.src).poll_read(cx, buffer))?;
        let n = buffer.filled().len() - before;
        reader.read_n += n as i64;
        reader.md5.write_from(&buffer.filled()[before..]);

        // io.EOF: zero bytes read into a non-empty buffer
        if n == 0 && rem > 0 && reader.checksum.len() != 0 {
            reader.verify_checksum()?;
        }
        Poll::Ready(Ok(()))
    }
}

impl Reader {
    // verifyChecksum compares the ETag of all content read so far with the expected checksum.
    fn verify_checksum(&self) -> std::io::Result<()> {
        let etag = self.e_tag();
        if equal(&etag, &self.checksum) {
            return Ok(());
        }
        Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            VerifyError {
                expected: self.checksum.clone(),
                computed: etag,
            },
        ))
    }
}

// ETag returns the ETag of all the content read
// so far. Reading more content changes the MD5
// checksum. Therefore, calling ETag multiple
// times may return different results.
impl Tagger for Reader {
    fn e_tag(&self) -> ETag {
        let sum = self.md5.sum(Vec::new());
        ETag(sum)
    }
}

// VerifyError is an error signaling that a
// computed ETag does not match an expected
// ETag.
#[derive(Debug, Clone)]
pub struct VerifyError {
    pub expected: ETag,
    pub computed: ETag,
}

impl VerifyError {
    pub fn error(&self) -> String {
        format!(
            "etag: expected ETag {:?} does not match computed ETag {:?}",
            self.expected.string(),
            self.computed.string()
        )
    }
}

impl std::fmt::Display for VerifyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.error())
    }
}

impl std::error::Error for VerifyError {}

// UUIDHash - use uuid to make md5sum
pub struct UUIDHash {
    uuid: Vec<u8>,
}

// Write -  implement hash.Hash Write
// Sum -  implement md5.Sum
// Reset -  implement hash.Hash Reset
// Size -  implement hash.Hash Size
// BlockSize -  implement hash.Hash BlockSize
impl Hash for UUIDHash {
    fn write_from(&mut self, bytes: &[u8]) -> usize {
        bytes.len()
    }
    fn sum(&self, _b: Vec<u8>) -> Vec<u8> {
        self.uuid.clone()
    }
    fn reset(&mut self) {}
    fn size(&self) -> usize {
        self.uuid.len()
    }
    fn block_size(&self) -> usize {
        64 // md5.BlockSize
    }
}

// var _ hash.Hash = &UUIDHash{}

// NewUUIDHash - new UUIDHash
pub fn new_uuid_hash(uuid: Vec<u8>) -> UUIDHash {
    UUIDHash { uuid }
}

