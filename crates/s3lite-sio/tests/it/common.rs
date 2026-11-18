//! Shared helpers: configs, data, failing readers/writers and a from-the-spec reference encoder.
use aes_gcm::aead::{Aead, KeyInit, Payload};
use s3lite_sio::*;
use std::io::{Read, Write};

pub const V10: u8 = VERSION10;
pub const V20: u8 = VERSION20;
pub const PKG: usize = 65536 + 32;

pub fn key() -> Vec<u8> {
    (0u8..32).collect()
}

/// Encryption config pinned to one version and cipher with a fixed nonce (deterministic output).
pub fn cfg(version: u8, cipher: u8) -> Config {
    Config { key: key(), min_version: version, max_version: version, cipher_suites: vec![cipher], nonce: Some([7; 12]), ..Default::default() }
}

/// Decryption config that accepts everything.
pub fn open_cfg() -> Config {
    Config { key: key(), ..Default::default() }
}

pub fn data(n: usize) -> Vec<u8> {
    (0..n).map(|i| (i * 31 + 7) as u8).collect()
}

pub fn seal(c: Config, plain: &[u8]) -> Vec<u8> {
    encrypt_buffer(Vec::new(), plain, c).expect("encrypt")
}

pub fn open(ct: &[u8]) -> anyhow::Result<Vec<u8>> {
    decrypt_buffer(Vec::new(), ct, open_cfg())
}

/// The SioError at the root of an error: returned directly (configuration errors) or wrapped in a
/// `std::io::Error` (stream errors).
pub fn root(e: &anyhow::Error) -> SioError {
    if let Some(s) = e.downcast_ref::<SioError>() {
        return *s;
    }
    let io = e.downcast_ref::<std::io::Error>().expect("an io::Error or a SioError");
    io_root(io)
}

pub fn io_root(e: &std::io::Error) -> SioError {
    *e.get_ref().expect("wrapped error").downcast_ref::<SioError>().expect("a SioError")
}

/// One DARE package built straight from the format description with the plain AEAD crates.
/// Position of a package inside a stream.
#[derive(Clone, Copy)]
pub struct Pos {
    pub version: u8,
    pub cipher: u8,
    pub seq: u32,
    pub last: bool,
}

pub fn reference(pos: Pos, rand: [u8; 12], payload: &[u8]) -> Vec<u8> {
    let Pos { version, cipher, seq, last } = pos;
    let mut h = [0u8; 16];
    h[0] = version;
    h[1] = cipher;
    h[2..4].copy_from_slice(&((payload.len() - 1) as u16).to_le_bytes());
    let mut nonce = [0u8; 12];
    if version == V20 {
        h[4..16].copy_from_slice(&rand);
        h[4] = if last { h[4] | 0x80 } else { h[4] & 0x7f };
        nonce.copy_from_slice(&h[4..16]);
        let n = u32::from_le_bytes([nonce[8], nonce[9], nonce[10], nonce[11]]) ^ seq;
        nonce[8..].copy_from_slice(&n.to_le_bytes());
    } else {
        h[4..8].copy_from_slice(&seq.to_le_bytes());
        h[8..16].copy_from_slice(&rand[..8]);
        nonce.copy_from_slice(&h[4..16]);
    }
    let p = Payload { msg: payload, aad: &h[..4] };
    let ct = if cipher == AES_GCM {
        aes_gcm::Aes256Gcm::new_from_slice(&key()).unwrap().encrypt((&nonce).into(), p).unwrap()
    } else {
        chacha20poly1305::ChaCha20Poly1305::new_from_slice(&key()).unwrap().encrypt((&nonce).into(), p).unwrap()
    };
    [h.to_vec(), ct].concat()
}

/// The one sync source type of the tests: serves `data` and optionally fails with
/// `ErrorKind::Other("boom")` instead of reporting the end of the data. (Coverage of a generic function
/// is the best single instantiation, so every reader test uses this type.)
pub struct Src {
    data: std::io::Cursor<Vec<u8>>,
    fail_at_end: bool,
}

impl Src {
    pub fn new(data: &[u8]) -> Self {
        Src { data: std::io::Cursor::new(data.to_vec()), fail_at_end: false }
    }

    pub fn failing(data: &[u8]) -> Self {
        Src { data: std::io::Cursor::new(data.to_vec()), fail_at_end: true }
    }
}

impl Read for Src {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        match self.data.read(buffer)? {
            0 if self.fail_at_end && !buffer.is_empty() => Err(std::io::Error::other("boom")),
            n => Ok(n),
        }
    }
}

/// Sync writer whose behaviour is chosen per test.
#[derive(Default)]
pub struct TestWriter {
    pub out: Vec<u8>,
    /// accept at most this many bytes per call (0 = unlimited)
    pub max: usize,
    pub fail_write: bool,
    pub zero_write: bool,
    pub fail_flush: bool,
    pub flushes: usize,
}

impl Write for TestWriter {
    fn write(&mut self, buffer: &[u8]) -> std::io::Result<usize> {
        if self.fail_write {
            return Err(std::io::Error::other("disk full"));
        }
        if self.zero_write {
            return Ok(0);
        }
        let n = if self.max == 0 { buffer.len() } else { buffer.len().min(self.max) };
        self.out.extend_from_slice(&buffer[..n]);
        Ok(n)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.flushes += 1;
        if self.fail_flush {
            return Err(std::io::Error::other("flush failed"));
        }
        Ok(())
    }
}
