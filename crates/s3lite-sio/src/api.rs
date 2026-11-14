use crate::prelude::*;
use std::collections::VecDeque;
use std::io::{Read, Write};
use tokio::io::{AsyncRead, AsyncWrite};
use super::*;

// ---------------------------------------------------------------------------------------------
// Output-type polymorphism

/// Conversion of the concrete adapter into whatever the caller wants (`Box<dyn Read + Send>`,
/// `Box<dyn AsyncRead + Send + Unpin>`, `Box<dyn AsyncWrite + Send + Unpin>`, the adapter itself, ...).
pub trait FromDare<T> {
    fn from_dare(t: T) -> Self;
}

impl<R> FromDare<DareReader<R>> for DareReader<R> {
    fn from_dare(t: DareReader<R>) -> Self {
        t
    }
}
impl<R: Read + Send + 'static> FromDare<DareReader<R>> for Box<dyn Read + Send> {
    fn from_dare(t: DareReader<R>) -> Self {
        Box::new(t)
    }
}
impl<R: AsyncRead + Send + Unpin + 'static> FromDare<DareReader<R>> for Box<dyn AsyncRead + Send + Unpin> {
    fn from_dare(t: DareReader<R>) -> Self {
        Box::new(t)
    }
}

impl<W> FromDare<DareWriter<W>> for DareWriter<W> {
    fn from_dare(t: DareWriter<W>) -> Self {
        t
    }
}
impl<W: Write + Send + 'static> FromDare<DareWriter<W>> for Box<dyn Write + Send> {
    fn from_dare(t: DareWriter<W>) -> Self {
        Box::new(t)
    }
}
impl<W: AsyncWrite + Send + Unpin + 'static> FromDare<DareWriter<W>> for Box<dyn AsyncWrite + Send + Unpin> {
    fn from_dare(t: DareWriter<W>) -> Self {
        Box::new(t)
    }
}

// ---------------------------------------------------------------------------------------------
// Public API

/// EncryptReader wraps the given src and returns an io.Reader which encrypts the data read from src
/// and returns the encrypted data. The config's Key must be 32 bytes long.
pub fn EncryptReader<R, O: FromDare<DareReader<R>>>(src: R, config: Config) -> Result<O> {
    let core = EncCore::new(&config).map_err(anyhow::Error::new)?;
    Ok(O::from_dare(DareReader::new(src, Core::Enc(core))))
}

/// DecryptReader wraps the given src and returns an io.Reader which decrypts the data read from src
/// and returns the decrypted data.
pub fn DecryptReader<R, O: FromDare<DareReader<R>>>(src: R, config: Config) -> Result<O> {
    let core = DecCore::new(&config).map_err(anyhow::Error::new)?;
    Ok(O::from_dare(DareReader::new(src, Core::Dec(core))))
}

/// EncryptWriter wraps the given dst and returns an io.WriteCloser which encrypts the data written to it
/// and writes the encrypted data to dst. The writer must be closed (`Close()` / `shutdown()`) to flush
/// the final package.
pub fn EncryptWriter<W, O: FromDare<DareWriter<W>>>(dst: W, config: Config) -> Result<O> {
    let core = EncCore::new(&config).map_err(anyhow::Error::new)?;
    Ok(O::from_dare(DareWriter::new(dst, Core::Enc(core))))
}

/// DecryptWriter wraps the given dst and returns an io.WriteCloser which decrypts the data written to it
/// and writes the decrypted data to dst. The writer must be closed to verify the stream is complete.
pub fn DecryptWriter<W, O: FromDare<DareWriter<W>>>(dst: W, config: Config) -> Result<O> {
    let core = DecCore::new(&config).map_err(anyhow::Error::new)?;
    Ok(O::from_dare(DareWriter::new(dst, Core::Dec(core))))
}

pub(super) fn copyThrough<R: Read, W: Write>(dst: &mut W, src: &mut R, core: Core) -> Result<u64> {
    let mut rd = DareReader::new(src, core);
    let mut total: u64 = 0;
    let mut buf = vec![0u8; 32 * 1024];
    loop {
        let n = rd.read(&mut buf)?;
        if n == 0 {
            break;
        }
        dst.write_all(&buf[..n])?;
        total += n as u64;
    }
    Ok(total)
}

/// Encrypt reads from src until it encounters an io.EOF and encrypts all received data.
/// The encrypted data is written to dst. It returns the number of bytes written to dst.
pub fn Encrypt<W: Write, R: Read>(dst: &mut W, src: &mut R, config: Config) -> Result<u64> {
    let core = EncCore::new(&config).map_err(anyhow::Error::new)?;
    copyThrough(dst, src, Core::Enc(core))
}

/// Decrypt reads from src until it encounters an io.EOF and decrypts all received data.
/// The decrypted data is written to dst. It returns the number of bytes written to dst.
pub fn Decrypt<W: Write, R: Read>(dst: &mut W, src: &mut R, config: Config) -> Result<u64> {
    let core = DecCore::new(&config).map_err(anyhow::Error::new)?;
    copyThrough(dst, src, Core::Dec(core))
}

/// Destination buffer of DecryptBuffer / EncryptBuffer (Go: `dst []byte`, nil allowed).
pub trait DstBuffer {
    fn into_dst(self) -> Vec<u8>;
}
impl DstBuffer for Vec<u8> {
    fn into_dst(self) -> Vec<u8> {
        self
    }
}
impl DstBuffer for Option<Vec<u8>> {
    fn into_dst(self) -> Vec<u8> {
        self.unwrap_or_default()
    }
}

/// DecryptBuffer decrypts src and appends the plaintext to dst, returning the extended dst.
pub fn DecryptBuffer<D: DstBuffer, S: AsRef<[u8]>>(dst: D, src: S, config: Config) -> Result<Vec<u8>> {
    let mut out = dst.into_dst();
    let mut input = std::io::Cursor::new(src.as_ref());
    Decrypt(&mut out, &mut input, config)?;
    Ok(out)
}

/// EncryptBuffer encrypts src and appends the ciphertext to dst, returning the extended dst.
pub fn EncryptBuffer<D: DstBuffer, S: AsRef<[u8]>>(dst: D, src: S, config: Config) -> Result<Vec<u8>> {
    let mut out = dst.into_dst();
    let mut input = std::io::Cursor::new(src.as_ref());
    Encrypt(&mut out, &mut input, config)?;
    Ok(out)
}

// ---------------------------------------------------------------------------------------------
// secure-io/sio-go subset: Algorithm / Stream (STREAM construction, used for KMS-managed config encryption)
//
// Layout verified against secure-io/sio-go v0.3.1 (sio.go / reader.go): AEAD nonce = nonce(8) || seqnum(4, little
// endian); seqnum 0 is spent on the associated-data tag `tag = AEAD.Seal(nil, nonce||0, nil, associatedData)`, data
// fragments are numbered from 1; every fragment is sealed with AD = flag || tag where flag is 0x00, or 0x80 for the
// final fragment; fragments hold 16 KiB (a full final fragment is possible: end of input is found by look-ahead).

/// Algorithm is a supported STREAM AEAD.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Algorithm {
    AES_256_GCM,
    ChaCha20Poly1305,
}

pub const AES_256_GCM: Algorithm = Algorithm::AES_256_GCM;
pub const ChaCha20Poly1305: Algorithm = Algorithm::ChaCha20Poly1305;

impl Algorithm {
    pub(super) fn name(&self) -> &'static str {
        match self {
            Algorithm::AES_256_GCM => "AES-256-GCM",
            Algorithm::ChaCha20Poly1305 => "ChaCha20Poly1305",
        }
    }

    /// Stream returns a new Stream using the given 256 bit key.
    pub fn Stream(&self, key: &[u8]) -> Result<Stream> {
        let cipher = match self {
            Algorithm::AES_256_GCM => AES_GCM,
            Algorithm::ChaCha20Poly1305 => CHACHA20_POLY1305,
        };
        let aead = AEAD::new(cipher, key).map_err(anyhow::Error::new)?;
        Ok(Stream { aead: Arc::new(aead), bufSize: DefaultBufSize })
    }
}

impl std::fmt::Display for Algorithm {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

impl Serialize for Algorithm {
    fn serialize<S: serde::Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.serialize_str(self.name())
    }
}

impl<'de> Deserialize<'de> for Algorithm {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        match s.as_str() {
            "AES-256-GCM" | "AES_256_GCM" => Ok(Algorithm::AES_256_GCM),
            "ChaCha20Poly1305" | "CHACHA20_POLY1305" | "ChaCha20-Poly1305" => Ok(Algorithm::ChaCha20Poly1305),
            other => Err(serde::de::Error::custom(format!("sio: unknown algorithm '{}'", other))),
        }
    }
}

/// DefaultBufSize is the default plaintext chunk size of a Stream.
pub const DefaultBufSize: usize = 1 << 14;

/// Stream provides STREAM-style authenticated encryption of byte streams.
pub struct Stream {
    pub(super) aead: Arc<AEAD>,
    pub(super) bufSize: usize,
}

impl Stream {
    /// NonceSize returns the size of the nonce in bytes.
    pub fn NonceSize(&self) -> usize {
        8
    }

    /// Overhead returns the size of the authentication tag per chunk.
    pub fn Overhead(&self) -> usize {
        tagSize
    }

    /// BufSize returns the plaintext chunk size.
    pub fn BufSize(&self) -> usize {
        self.bufSize
    }

    /// EncryptReader returns an io.Reader that encrypts everything read from src.
    pub fn EncryptReader<R: Read>(&self, src: R, nonce: &[u8], associatedData: Option<&[u8]>) -> StreamReader<R> {
        StreamReader::new(src, self.aead.clone(), nonce, associatedData, self.bufSize, true)
    }

    /// DecryptReader returns an io.Reader that decrypts everything read from src.
    pub fn DecryptReader<R: Read>(&self, src: R, nonce: &[u8], associatedData: Option<&[u8]>) -> StreamReader<R> {
        StreamReader::new(src, self.aead.clone(), nonce, associatedData, self.bufSize, false)
    }
}

/// StreamReader is the reader returned by Stream::{Encrypt,Decrypt}Reader.
pub struct StreamReader<R> {
    pub(super) src: R,
    pub(super) aead: Arc<AEAD>,
    pub(super) nonce: [u8; 8],
    pub(super) ad: Vec<u8>,
    pub(super) bufSize: usize,
    pub(super) encrypt: bool,
    pub(super) counter: u32,
    pub(super) pending: Vec<u8>,
    pub(super) out: VecDeque<u8>,
    pub(super) srcDone: bool,
    pub(super) finished: bool,
    pub(super) err: Option<SioError>,
}

impl<R: Read> StreamReader<R> {
    pub(super) fn new(src: R, aead: Arc<AEAD>, nonce: &[u8], ad: Option<&[u8]>, bufSize: usize, encrypt: bool) -> StreamReader<R> {
        let mut n = [0u8; 8];
        let l = std::cmp::min(8, nonce.len());
        n[..l].copy_from_slice(&nonce[..l]);
        // seqnum 0 authenticates the user supplied associated data: the sealed empty message is the 16 byte tag.
        let mut n0 = [0u8; 12];
        n0[..8].copy_from_slice(&n);
        let tag = aead.seal(&n0, ad.unwrap_or(&[]), &[]);
        let mut adBase = vec![0x00u8];
        adBase.extend_from_slice(&tag);
        StreamReader { src, aead, nonce: n, ad: adBase, bufSize, encrypt, counter: 1, pending: Vec::new(), out: VecDeque::new(), srcDone: false, finished: false, err: None }
    }

    pub(super) fn chunkNonce(&self) -> [u8; 12] {
        let mut n = [0u8; 12];
        n[..8].copy_from_slice(&self.nonce);
        n[8..].copy_from_slice(&self.counter.to_le_bytes());
        n
    }

    pub(super) fn step(&mut self) {
        let inChunk = if self.encrypt { self.bufSize } else { self.bufSize + tagSize };
        // fill: need inChunk+1 bytes to know the chunk is not the last one.
        while self.pending.len() <= inChunk && !self.srcDone {
            let mut tmp = vec![0u8; inChunk + 1 - self.pending.len()];
            match self.src.read(&mut tmp) {
                Ok(0) => self.srcDone = true,
                Ok(n) => self.pending.extend_from_slice(&tmp[..n]),
                Err(_) => {
                    // surface IO errors as authenticity errors would hide them; keep the message.
                    self.err = Some(SioError("sio: read error"));
                    return;
                }
            }
        }
        let (chunk, last): (Vec<u8>, bool) = if self.pending.len() > inChunk {
            (self.pending.drain(..inChunk).collect(), false)
        } else {
            (std::mem::take(&mut self.pending), true)
        };
        let nonce = self.chunkNonce();
        let mut adFrag = self.ad.clone();
        adFrag[0] = if last { 0x80 } else { 0x00 };
        if self.encrypt {
            let ct = self.aead.seal(&nonce, &adFrag, &chunk);
            self.out.extend(ct);
        } else {
            if chunk.len() < tagSize {
                self.err = Some(NotAuthentic);
                return;
            }
            match self.aead.open(&nonce, &adFrag, &chunk) {
                Ok(p) => self.out.extend(p),
                Err(e) => {
                    self.err = Some(e);
                    return;
                }
            }
        }
        self.counter = self.counter.wrapping_add(1);
        if last {
            self.finished = true;
        }
    }
}

impl<R: Read> Read for StreamReader<R> {
    fn read(&mut self, dst: &mut [u8]) -> std::io::Result<usize> {
        loop {
            if !self.out.is_empty() {
                let n = std::cmp::min(dst.len(), self.out.len());
                for (i, b) in self.out.drain(..n).enumerate() {
                    dst[i] = b;
                }
                return Ok(n);
            }
            if let Some(e) = self.err {
                return Err(ioErr(e));
            }
            if self.finished {
                return Ok(0);
            }
            self.step();
        }
    }
}
