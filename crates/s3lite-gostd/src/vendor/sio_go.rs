//! vendor shim `sio_go` (owner: G4) -- stand-in for github.com/secure-io/sio-go (streaming AEAD).
//!
//! Only the encrypting side used by the inspect handler is implemented: `AES_256_GCM.Stream(key)`,
//! `Stream.NonceSize()`, `Stream.EncryptWriter(w, nonce, aad)`, `EncryptWriter.Write/Close`.
//! Fragments are `bufSize` (16 KiB) plaintext bytes each, sealed with nonce = prefix || seq(u32 LE) and
//! associated data = flag || aad, where flag is 0x00 for ordinary and 0x80 for the final fragment.
//! TODO(port): verify the exact sio-go wire constants (nonce counter endianness / AD layout) against a Go
//! decryptor; add DecryptReader if a caller needs it.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;
use aes_gcm::aead::{Aead, KeyInit, Payload};
use parking_lot::Mutex;
use std::sync::Arc;

/// BufSize is the default size of the plaintext fragments (16 KiB).
pub const BufSize: usize = 1 << 14;

const tagSize: usize = 16;

/// Algorithm identifies an AEAD (sio-go exposes `sio.AES_256_GCM`, `sio.ChaCha20Poly1305`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Algorithm {
    AES_256_GCM,
    ChaCha20Poly1305,
}

pub const AES_256_GCM: Algorithm = Algorithm::AES_256_GCM;
pub const ChaCha20Poly1305: Algorithm = Algorithm::ChaCha20Poly1305;

enum Cipher {
    Aes(aes_gcm::Aes256Gcm),
    ChaCha(chacha20poly1305::ChaCha20Poly1305),
}

/// Stream provides the encryption (and decryption) of a data stream with a given key.
pub struct Stream {
    cipher: Cipher,
    bufSize: usize,
}

impl Algorithm {
    /// Stream returns a new Stream for the algorithm with the given 32 byte key.
    pub fn Stream(&self, key: &[u8]) -> Result<Stream> {
        if key.len() != 32 {
            return Err(anyhow!("sio: invalid key size {}", key.len()));
        }
        let cipher = match self {
            Algorithm::AES_256_GCM => Cipher::Aes(aes_gcm::Aes256Gcm::new_from_slice(key).map_err(|e| anyhow!("{}", e))?),
            Algorithm::ChaCha20Poly1305 => Cipher::ChaCha(chacha20poly1305::ChaCha20Poly1305::new_from_slice(key).map_err(|e| anyhow!("{}", e))?),
        };
        Ok(Stream { cipher, bufSize: BufSize })
    }
}

impl Stream {
    /// NonceSize returns the size of the stream nonce (AEAD nonce size minus the 4 byte sequence number).
    pub fn NonceSize(&self) -> usize {
        12 - 4
    }

    /// Overhead returns the size overhead per fragment.
    pub fn Overhead(&self) -> usize {
        tagSize
    }

    /// EncryptWriter returns a new EncryptWriter which encrypts everything written to it and writes the
    /// ciphertext to w. The writer must be closed to flush the final fragment.
    pub fn EncryptWriter(self: &Stream, w: &mut dyn crate::vendor::net_http::ResponseWriter, nonce: &[u8], associatedData: Option<&[u8]>) -> EncryptWriter {
        if nonce.len() != self.NonceSize() {
            panic!("sio: invalid nonce size");
        }
        // SAFETY: the Go original keeps `w` for as long as the writer lives; the caller guarantees `w` outlives
        // the EncryptWriter (it is closed before the handler returns).
        let w: &'static mut (dyn crate::vendor::net_http::ResponseWriter + 'static) = unsafe { std::mem::transmute(w) };
        let cipher = match &self.cipher {
            Cipher::Aes(c) => Cipher::Aes(c.clone()),
            Cipher::ChaCha(c) => Cipher::ChaCha(c.clone()),
        };
        EncryptWriter {
            inner: Arc::new(Mutex::new(encInner {
                w: w as *mut (dyn crate::vendor::net_http::ResponseWriter + 'static),
                cipher,
                bufSize: self.bufSize,
                nonce: nonce.to_vec(),
                ad: associatedData.map(|a| a.to_vec()).unwrap_or_default(),
                seqNum: 0,
                buf: Vec::new(),
                closed: false,
            })),
        }
    }
}

struct encInner {
    w: *mut (dyn crate::vendor::net_http::ResponseWriter + 'static),
    cipher: Cipher,
    bufSize: usize,
    nonce: Vec<u8>,
    ad: Vec<u8>,
    seqNum: u32,
    buf: Vec<u8>,
    closed: bool,
}

unsafe impl Send for encInner {}

impl encInner {
    fn seal(&mut self, plain: &[u8], last: bool) -> Result<()> {
        let mut nonce = [0u8; 12];
        nonce[..self.nonce.len()].copy_from_slice(&self.nonce);
        nonce[self.nonce.len()..].copy_from_slice(&self.seqNum.to_le_bytes());
        let mut ad = Vec::with_capacity(1 + self.ad.len());
        ad.push(if last { 0x80 } else { 0x00 });
        ad.extend_from_slice(&self.ad);
        let payload = Payload { msg: plain, aad: &ad };
        let ct = match &self.cipher {
            Cipher::Aes(c) => c.encrypt(aes_gcm::Nonce::from_slice(&nonce), payload),
            Cipher::ChaCha(c) => c.encrypt(chacha20poly1305::Nonce::from_slice(&nonce), payload),
        }
        .map_err(|e| anyhow!("sio: encryption failed: {}", e))?;
        self.seqNum = self.seqNum.checked_add(1).ok_or_else(|| anyhow!("sio: sequence number overflow"))?;
        let w = unsafe { &mut *self.w };
        let mut off = 0;
        while off < ct.len() {
            let n = w.Write(&ct[off..])?;
            if n == 0 {
                return Err(anyhow!("short write"));
            }
            off += n;
        }
        Ok(())
    }

    fn write(&mut self, p: &[u8]) -> Result<usize> {
        if self.closed {
            return Err(anyhow!("sio: write on closed writer"));
        }
        self.buf.extend_from_slice(p);
        // Keep at least one (possibly full) fragment buffered: it may turn out to be the final one.
        while self.buf.len() > self.bufSize {
            let frag: Vec<u8> = self.buf.drain(..self.bufSize).collect();
            self.seal(&frag, false)?;
        }
        Ok(p.len())
    }

    fn close(&mut self) -> Result<()> {
        if self.closed {
            return Ok(());
        }
        self.closed = true;
        let frag = std::mem::take(&mut self.buf);
        self.seal(&frag, true)
    }
}

/// EncryptWriter wraps an io.Writer and encrypts and authenticates everything written to it.
/// It is cheap to clone; all clones share the same stream state.
#[derive(Clone)]
pub struct EncryptWriter {
    inner: Arc<Mutex<encInner>>,
}

impl EncryptWriter {
    /// Write encrypts and writes p to the underlying writer.
    pub fn Write(&self, p: &[u8]) -> Result<usize> {
        self.inner.lock().write(p)
    }

    /// Close writes the final fragment. It must be called to finish the stream.
    pub fn Close(&self) -> Result<()> {
        self.inner.lock().close()
    }
}

impl std::io::Write for EncryptWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        EncryptWriter::Write(self, buf).map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e.to_string()))
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
