//! PORT OF go-src/internal/etag/reader.go (198 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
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
    fn ETag(&self) -> ETag;
}

// hash.Hash (the subset used here)
pub trait Hash: Send {
    fn Write(&mut self, p: &[u8]) -> usize;
    fn Sum(&self, b: Vec<u8>) -> Vec<u8>;
    fn Reset(&mut self);
    fn Size(&self) -> usize;
    fn BlockSize(&self) -> usize;
}

// crypto/md5 as hash.Hash
impl Hash for md5::Md5 {
    fn Write(&mut self, p: &[u8]) -> usize {
        self.update(p);
        p.len()
    }
    fn Sum(&self, b: Vec<u8>) -> Vec<u8> {
        let mut b = b;
        b.extend_from_slice(&self.clone().finalize());
        b
    }
    fn Reset(&mut self) {
        Digest::reset(self);
    }
    fn Size(&self) -> usize {
        16
    }
    fn BlockSize(&self) -> usize {
        64
    }
}

pub struct wrapReader {
    pub Reader: IoReader,
    pub Tagger: Option<Arc<dyn Tagger + Send + Sync>>,
}

// var _ Tagger = wrapReader{} // compiler check

// ETag returns the ETag of the underlying Tagger.
impl Tagger for wrapReader {
    fn ETag(&self) -> ETag {
        match &self.Tagger {
            None => ETag(Vec::new()),
            Some(t) => t.ETag(),
        }
    }
}

impl AsyncRead for wrapReader {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.get_mut().Reader).poll_read(cx, buf)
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
pub fn Wrap(wrapped: IoReader, content: Option<Arc<dyn Tagger + Send + Sync>>) -> wrapReader {
    if let Some(t) = content {
        return wrapReader {
            Reader: wrapped,
            Tagger: Some(t),
        };
    }
    wrapReader {
        Reader: wrapped,
        Tagger: None,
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

    readN: i64,
}

// NewReader returns a new Reader that computes the
// MD5 checksum of the content read from r as ETag.
//
// If the provided etag is not nil the returned
// Reader compares the etag with the computed
// MD5 sum once the r returns io.EOF.
pub fn NewReader(ctx: impl crate::vendor::context::AsCtx, r: IoReader, etag: ETag, forceMD5: &[u8]) -> Reader {
        let ctx: tokio_util::sync::CancellationToken = crate::vendor::context::AsCtx::as_ctx(&ctx).token.clone();
    // TODO(port): `if er, ok := r.(*Reader); ok { if er.readN == 0 && Equal(etag, er.checksum) { return er } }`
    // needs a downcast of the boxed reader; skipped (pure optimization).
    if forceMD5.len() != 0 {
        return Reader {
            src: r,
            md5: Box::new(NewUUIDHash(forceMD5.to_vec())),
            checksum: etag,
            readN: 0,
        };
    }
    Reader {
        src: r,
        md5: Box::new(md5::Md5::new()),
        checksum: etag,
        readN: 0,
    }
}

// Read reads up to len(p) bytes from the underlying
// io.Reader as specified by the io.Reader interface.
impl AsyncRead for Reader {
    fn poll_read(self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        let r = self.get_mut();
        let before = buf.filled().len();
        let rem = buf.remaining();
        match Pin::new(&mut r.src).poll_read(cx, buf) {
            Poll::Pending => Poll::Pending,
            Poll::Ready(Err(e)) => Poll::Ready(Err(e)),
            Poll::Ready(Ok(())) => {
                let n = buf.filled().len() - before;
                r.readN += n as i64;
                r.md5.Write(&buf.filled()[before..]);

                // io.EOF: zero bytes read into a non-empty buffer
                if n == 0 && rem > 0 && r.checksum.len() != 0 {
                    let etag = r.ETag();
                    if !Equal(&etag, &r.checksum) {
                        return Poll::Ready(Err(std::io::Error::new(
                            std::io::ErrorKind::InvalidData,
                            VerifyError {
                                Expected: r.checksum.clone(),
                                Computed: etag,
                            },
                        )));
                    }
                }
                Poll::Ready(Ok(()))
            }
        }
    }
}

// ETag returns the ETag of all the content read
// so far. Reading more content changes the MD5
// checksum. Therefore, calling ETag multiple
// times may return different results.
impl Tagger for Reader {
    fn ETag(&self) -> ETag {
        let sum = self.md5.Sum(Vec::new());
        ETag(sum)
    }
}

// VerifyError is an error signaling that a
// computed ETag does not match an expected
// ETag.
#[derive(Debug, Clone)]
pub struct VerifyError {
    pub Expected: ETag,
    pub Computed: ETag,
}

impl VerifyError {
    pub fn Error(&self) -> String {
        format!(
            "etag: expected ETag {:?} does not match computed ETag {:?}",
            self.Expected.String(),
            self.Computed.String()
        )
    }
}

impl std::fmt::Display for VerifyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.Error())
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
    fn Write(&mut self, p: &[u8]) -> usize {
        p.len()
    }
    fn Sum(&self, b: Vec<u8>) -> Vec<u8> {
        self.uuid.clone()
    }
    fn Reset(&mut self) {}
    fn Size(&self) -> usize {
        self.uuid.len()
    }
    fn BlockSize(&self) -> usize {
        64 // md5.BlockSize
    }
}

// var _ hash.Hash = &UUIDHash{}

// NewUUIDHash - new UUIDHash
pub fn NewUUIDHash(uuid: Vec<u8>) -> UUIDHash {
    UUIDHash { uuid }
}

// Go-style io.Reader adapters (kept here: the trait lives in the gostd crate, the types in this one).
s3lite_gostd::impl_io_Reader_async!(wrapReader, Reader);
