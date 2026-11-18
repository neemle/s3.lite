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
    fn from_dare(source: T) -> Self;
}

impl<R> FromDare<DareReader<R>> for DareReader<R> {
    fn from_dare(reader: DareReader<R>) -> Self {
        reader
    }
}
impl<R: Read + Send + 'static> FromDare<DareReader<R>> for Box<dyn Read + Send> {
    fn from_dare(reader: DareReader<R>) -> Self {
        Box::new(reader)
    }
}
impl<R: AsyncRead + Send + Unpin + 'static> FromDare<DareReader<R>> for Box<dyn AsyncRead + Send + Unpin> {
    fn from_dare(reader: DareReader<R>) -> Self {
        Box::new(reader)
    }
}

impl<W> FromDare<DareWriter<W>> for DareWriter<W> {
    fn from_dare(writer: DareWriter<W>) -> Self {
        writer
    }
}
impl<W: Write + Send + 'static> FromDare<DareWriter<W>> for Box<dyn Write + Send> {
    fn from_dare(writer: DareWriter<W>) -> Self {
        Box::new(writer)
    }
}
impl<W: AsyncWrite + Send + Unpin + 'static> FromDare<DareWriter<W>> for Box<dyn AsyncWrite + Send + Unpin> {
    fn from_dare(writer: DareWriter<W>) -> Self {
        Box::new(writer)
    }
}

// ---------------------------------------------------------------------------------------------
// Public API

/// EncryptReader wraps the given src and returns an io.Reader which encrypts the data read from src
/// and returns the encrypted data. The config's Key must be 32 bytes long.
pub fn encrypt_reader<R, O: FromDare<DareReader<R>>>(source: R, config: Config) -> Result<O> {
    let core = EncCore::new(&config).map_err(anyhow::Error::new)?;
    Ok(O::from_dare(DareReader::new(source, Core::Enc(core))))
}

/// DecryptReader wraps the given src and returns an io.Reader which decrypts the data read from src
/// and returns the decrypted data.
pub fn decrypt_reader<R, O: FromDare<DareReader<R>>>(source: R, config: Config) -> Result<O> {
    let core = DecCore::new(&config).map_err(anyhow::Error::new)?;
    Ok(O::from_dare(DareReader::new(source, Core::Dec(core))))
}

/// EncryptWriter wraps the given dst and returns an io.WriteCloser which encrypts the data written to it
/// and writes the encrypted data to dst. The writer must be closed (`Close()` / `shutdown()`) to flush
/// the final package.
pub fn encrypt_writer<W, O: FromDare<DareWriter<W>>>(destination: W, config: Config) -> Result<O> {
    let core = EncCore::new(&config).map_err(anyhow::Error::new)?;
    Ok(O::from_dare(DareWriter::new(destination, Core::Enc(core))))
}

/// DecryptWriter wraps the given dst and returns an io.WriteCloser which decrypts the data written to it
/// and writes the decrypted data to dst. The writer must be closed to verify the stream is complete.
pub fn decrypt_writer<W, O: FromDare<DareWriter<W>>>(destination: W, config: Config) -> Result<O> {
    let core = DecCore::new(&config).map_err(anyhow::Error::new)?;
    Ok(O::from_dare(DareWriter::new(destination, Core::Dec(core))))
}

pub(super) fn copy_through<R: Read, W: Write>(destination: &mut W, source: &mut R, core: Core) -> Result<u64> {
    let mut reader = DareReader::new(source, core);
    let mut total: u64 = 0;
    let mut buffer = vec![0u8; 32 * 1024];
    loop {
        let n = reader.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        destination.write_all(&buffer[..n])?;
        total += n as u64;
    }
    Ok(total)
}

/// Encrypt reads from src until it encounters an io.EOF and encrypts all received data.
/// The encrypted data is written to dst. It returns the number of bytes written to dst.
pub fn encrypt<W: Write, R: Read>(destination: &mut W, source: &mut R, config: Config) -> Result<u64> {
    let core = EncCore::new(&config).map_err(anyhow::Error::new)?;
    copy_through(destination, source, Core::Enc(core))
}

/// Decrypt reads from src until it encounters an io.EOF and decrypts all received data.
/// The decrypted data is written to dst. It returns the number of bytes written to dst.
pub fn decrypt<W: Write, R: Read>(destination: &mut W, source: &mut R, config: Config) -> Result<u64> {
    let core = DecCore::new(&config).map_err(anyhow::Error::new)?;
    copy_through(destination, source, Core::Dec(core))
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
pub fn decrypt_buffer<D: DstBuffer, S: AsRef<[u8]>>(destination: D, source: S, config: Config) -> Result<Vec<u8>> {
    let mut out = destination.into_dst();
    let mut input = std::io::Cursor::new(source.as_ref());
    decrypt(&mut out, &mut input, config)?;
    Ok(out)
}

/// EncryptBuffer encrypts src and appends the ciphertext to dst, returning the extended dst.
pub fn encrypt_buffer<D: DstBuffer, S: AsRef<[u8]>>(destination: D, source: S, config: Config) -> Result<Vec<u8>> {
    let mut out = destination.into_dst();
    let mut input = std::io::Cursor::new(source.as_ref());
    encrypt(&mut out, &mut input, config)?;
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
    Aes256Gcm,
    ChaCha20Poly1305,
}

pub const AES_256_GCM: Algorithm = Algorithm::Aes256Gcm;
pub const CHA_CHA20_POLY1305: Algorithm = Algorithm::ChaCha20Poly1305;

impl Algorithm {
    pub(super) fn name(&self) -> &'static str {
        match self {
            Algorithm::Aes256Gcm => "AES-256-GCM",
            Algorithm::ChaCha20Poly1305 => "ChaCha20Poly1305",
        }
    }

    /// Stream returns a new Stream using the given 256 bit key.
    pub fn stream(&self, key: &[u8]) -> Result<Stream> {
        let cipher = match self {
            Algorithm::Aes256Gcm => AES_GCM,
            Algorithm::ChaCha20Poly1305 => CHACHA20_POLY1305,
        };
        let aead = AEAD::new(cipher, key).map_err(anyhow::Error::new)?;
        Ok(Stream { aead: Arc::new(aead), buf_size: DEFAULT_BUF_SIZE })
    }
}

impl std::fmt::Display for Algorithm {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

impl Serialize for Algorithm {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        serializer.serialize_str(self.name())
    }
}

impl<'de> Deserialize<'de> for Algorithm {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        match text.as_str() {
            "AES-256-GCM" | "AES_256_GCM" => Ok(Algorithm::Aes256Gcm),
            "ChaCha20Poly1305" | "CHACHA20_POLY1305" | "ChaCha20-Poly1305" => Ok(Algorithm::ChaCha20Poly1305),
            other => Err(serde::de::Error::custom(format!("sio: unknown algorithm '{other}'"))),
        }
    }
}

/// DefaultBufSize is the default plaintext chunk size of a Stream.
pub const DEFAULT_BUF_SIZE: usize = 1 << 14;

/// Stream provides STREAM-style authenticated encryption of byte streams.
pub struct Stream {
    pub(super) aead: Arc<AEAD>,
    pub(super) buf_size: usize,
}

impl Stream {
    /// NonceSize returns the size of the nonce in bytes.
    pub fn nonce_size(&self) -> usize {
        8
    }

    /// Overhead returns the size of the authentication tag per chunk.
    pub fn overhead(&self) -> usize {
        TAG_SIZE
    }

    /// BufSize returns the plaintext chunk size.
    pub fn buf_size(&self) -> usize {
        self.buf_size
    }

    /// EncryptReader returns an io.Reader that encrypts everything read from src.
    pub fn encrypt_reader<R: Read>(&self, source: R, nonce: &[u8], associated_data: Option<&[u8]>) -> StreamReader<R> {
        StreamReader::new(source, self, nonce, associated_data, true)
    }

    /// EncryptWriter returns a writer that encrypts everything written to it and writes the ciphertext to dst. The
    /// writer must be finished with `Close` to seal the final fragment.
    pub fn encrypt_writer<W: Write>(&self, destination: W, nonce: &[u8], associated_data: Option<&[u8]>) -> StreamWriter<W> {
        let (nonce, ad) = stream_header(&self.aead, nonce, associated_data);
        StreamWriter { dst: destination, aead: self.aead.clone(), nonce, ad, buf_size: self.buf_size, counter: 1, buf: Vec::new(), closed: false }
    }

    /// DecryptReader returns an io.Reader that decrypts everything read from src.
    pub fn decrypt_reader<R: Read>(&self, source: R, nonce: &[u8], associated_data: Option<&[u8]>) -> StreamReader<R> {
        StreamReader::new(source, self, nonce, associated_data, false)
    }
}

/// The stream nonce (8 bytes) and the base associated data (`flag || tag`) of a STREAM: seqnum 0 authenticates the user
/// supplied associated data, the sealed empty message is the 16 byte tag.
fn stream_header(aead: &AEAD, nonce: &[u8], ad: Option<&[u8]>) -> ([u8; 8], Vec<u8>) {
    let mut n = [0u8; 8];
    let length = std::cmp::min(8, nonce.len());
    n[..length].copy_from_slice(&nonce[..length]);
    let mut n0 = [0u8; 12];
    n0[..8].copy_from_slice(&n);
    let tag = aead.seal(&n0, ad.unwrap_or(&[]), &[]);
    let mut ad_base = vec![0x00u8];
    ad_base.extend_from_slice(&tag);
    (n, ad_base)
}

/// StreamReader is the reader returned by Stream::{Encrypt,Decrypt}Reader.
pub struct StreamReader<R> {
    pub(super) src: R,
    pub(super) aead: Arc<AEAD>,
    pub(super) nonce: [u8; 8],
    pub(super) ad: Vec<u8>,
    pub(super) buf_size: usize,
    pub(super) encrypt: bool,
    pub(super) counter: u32,
    pub(super) pending: Vec<u8>,
    pub(super) out: VecDeque<u8>,
    pub(super) src_done: bool,
    pub(super) finished: bool,
    pub(super) err: Option<SioError>,
}

impl<R: Read> StreamReader<R> {
    pub(super) fn new(source: R, stream: &Stream, nonce: &[u8], ad: Option<&[u8]>, encrypt: bool) -> StreamReader<R> {
        let (n, ad_base) = stream_header(&stream.aead, nonce, ad);
        StreamReader { src: source, aead: stream.aead.clone(), nonce: n, ad: ad_base, buf_size: stream.buf_size, encrypt, counter: 1, pending: Vec::new(), out: VecDeque::new(), src_done: false, finished: false, err: None }
    }

    pub(super) fn chunk_nonce(&self) -> [u8; 12] {
        let mut n = [0u8; 12];
        n[..8].copy_from_slice(&self.nonce);
        n[8..].copy_from_slice(&self.counter.to_le_bytes());
        n
    }

    pub(super) fn step(&mut self) {
        let in_chunk = if self.encrypt { self.buf_size } else { self.buf_size + TAG_SIZE };
        if let Err(error) = self.fill(in_chunk) {
            self.err = Some(error);
            return;
        }
        let (chunk, last): (Vec<u8>, bool) = if self.pending.len() > in_chunk {
            (self.pending.drain(..in_chunk).collect(), false)
        } else {
            (std::mem::take(&mut self.pending), true)
        };
        let nonce = self.chunk_nonce();
        let mut ad_frag = self.ad.clone();
        ad_frag[0] = if last { 0x80 } else { 0x00 };
        if let Err(error) = self.transform(&nonce, &ad_frag, &chunk) {
            self.err = Some(error);
            return;
        }
        self.counter = self.counter.wrapping_add(1);
        if last {
            self.finished = true;
        }
    }

    /// Reads from the source until `pending` holds inChunk+1 bytes (to know the chunk is not the last one) or it ended.
    fn fill(&mut self, in_chunk: usize) -> std::result::Result<(), SioError> {
        while self.pending.len() <= in_chunk && !self.src_done {
            let mut temporary = vec![0u8; in_chunk + 1 - self.pending.len()];
            match self.src.read(&mut temporary) {
                Ok(0) => self.src_done = true,
                Ok(n) => self.pending.extend_from_slice(&temporary[..n]),
                // surface IO errors as authenticity errors would hide them; keep the message.
                Err(_) => return Err(SioError("sio: read error")),
            }
        }
        Ok(())
    }

    /// Seals (encrypt) or opens (decrypt) one chunk into the output.
    fn transform(&mut self, nonce: &[u8; 12], ad_frag: &[u8], chunk: &[u8]) -> std::result::Result<(), SioError> {
        if self.encrypt {
            let ct = self.aead.seal(nonce, ad_frag, chunk);
            self.out.extend(ct);
            return Ok(());
        }
        if chunk.len() < TAG_SIZE {
            return Err(NOT_AUTHENTIC);
        }
        let plain = self.aead.open(nonce, ad_frag, chunk)?;
        self.out.extend(plain);
        Ok(())
    }

    /// Moves what has been produced into `dst`.
    fn copy_out(&mut self, destination: &mut [u8]) -> usize {
        let n = std::cmp::min(destination.len(), self.out.len());
        for (i, byte) in self.out.drain(..n).enumerate() {
            destination[i] = byte;
        }
        n
    }
}

impl<R: Read> Read for StreamReader<R> {
    fn read(&mut self, destination: &mut [u8]) -> std::io::Result<usize> {
        loop {
            if !self.out.is_empty() {
                return Ok(self.copy_out(destination));
            }
            if let Some(error) = self.err {
                return Err(io_err(error));
            }
            if self.finished {
                return Ok(0);
            }
            self.step();
        }
    }
}

/// StreamWriter is the writer returned by Stream::EncryptWriter (sio-go `EncWriter`: a fragment is only sealed once more
/// data follows it, so the last fragment may be a full one).
pub struct StreamWriter<W> {
    pub(super) dst: W,
    aead: Arc<AEAD>,
    nonce: [u8; 8],
    ad: Vec<u8>,
    buf_size: usize,
    counter: u32,
    buf: Vec<u8>,
    closed: bool,
}

impl<W: Write> StreamWriter<W> {
    fn seal(&mut self, plain: &[u8], last: bool) -> std::io::Result<()> {
        let mut nonce = [0u8; 12];
        nonce[..8].copy_from_slice(&self.nonce);
        nonce[8..].copy_from_slice(&self.counter.to_le_bytes());
        let mut ad = self.ad.clone();
        ad[0] = if last { 0x80 } else { 0x00 };
        let ct = self.aead.seal(&nonce, &ad, plain);
        self.counter = self.counter.checked_add(1).ok_or_else(|| io_err(SioError("sio: sequence number overflow")))?;
        self.dst.write_all(&ct)
    }

    /// Close seals and writes the final fragment. It must be called to finish the stream; a second call is a no-op.
    pub fn close(&mut self) -> std::io::Result<()> {
        if std::mem::replace(&mut self.closed, true) {
            return Ok(());
        }
        let last = std::mem::take(&mut self.buf);
        self.seal(&last, true)?;
        self.dst.flush()
    }
}

impl<W: Write> Write for StreamWriter<W> {
    fn write(&mut self, buffer: &[u8]) -> std::io::Result<usize> {
        if self.closed {
            return Err(std::io::Error::new(std::io::ErrorKind::Other, "sio: write on closed writer"));
        }
        self.buf.extend_from_slice(buffer);
        while self.buf.len() > self.buf_size {
            let rest = self.buf.split_off(self.buf_size);
            let frag = std::mem::replace(&mut self.buf, rest);
            self.seal(&frag, false)?;
        }
        Ok(buffer.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
