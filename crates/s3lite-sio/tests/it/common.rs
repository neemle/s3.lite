//! Shared helpers: configs, data, failing readers/writers and a from-the-spec reference encoder.
use aes_gcm::aead::{Aead, KeyInit, Payload};
use s3lite_sio::*;
use std::io::{Read, Write};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use tokio::io::AsyncWrite;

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

pub fn seal(config: Config, plain: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    encrypt(&mut out, &mut &plain[..], config).expect("encrypt");
    out
}

pub fn open(ct: &[u8]) -> anyhow::Result<Vec<u8>> {
    decrypt_buffer(Vec::new(), ct, open_cfg())
}

/// The SioError at the root of an error: returned directly (configuration errors) or wrapped in a
/// `std::io::Error` (stream errors).
pub fn root(error: &anyhow::Error) -> SioError {
    if let Some(downcast_ref) = error.downcast_ref::<SioError>() {
        return *downcast_ref;
    }
    let io = error.downcast_ref::<std::io::Error>().expect("an io::Error or a SioError");
    io_root(io)
}

pub fn io_root(error: &std::io::Error) -> SioError {
    *error.get_ref().expect("wrapped error").downcast_ref::<SioError>().expect("a SioError")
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
    let mut items = [0u8; 16];
    items[0] = version;
    items[1] = cipher;
    items[2..4].copy_from_slice(&((payload.len() - 1) as u16).to_le_bytes());
    let mut nonce = [0u8; 12];
    if version == V20 {
        items[4..16].copy_from_slice(&rand);
        items[4] = if last { items[4] | 0x80 } else { items[4] & 0x7f };
        nonce.copy_from_slice(&items[4..16]);
        let n = u32::from_le_bytes([nonce[8], nonce[9], nonce[10], nonce[11]]) ^ seq;
        nonce[8..].copy_from_slice(&n.to_le_bytes());
    } else {
        items[4..8].copy_from_slice(&seq.to_le_bytes());
        items[8..16].copy_from_slice(&rand[..8]);
        nonce.copy_from_slice(&items[4..16]);
    }
    let test_payload = Payload { msg: payload, aad: &items[..4] };
    let ct = if cipher == AES_GCM {
        aes_gcm::Aes256Gcm::new_from_slice(&key()).unwrap().encrypt((&nonce).into(), test_payload).unwrap()
    } else {
        chacha20poly1305::ChaCha20Poly1305::new_from_slice(&key()).unwrap().encrypt((&nonce).into(), test_payload).unwrap()
    };
    [items.to_vec(), ct].concat()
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

/// Sync writer that keeps what it is given and can be told to fail.
#[derive(Default)]
pub struct TestWriter {
    pub out: Vec<u8>,
    pub fail_write: bool,
}

impl Write for TestWriter {
    fn write(&mut self, buffer: &[u8]) -> std::io::Result<usize> {
        if self.fail_write {
            return Err(std::io::Error::other("disk full"));
        }
        self.out.extend_from_slice(buffer);
        Ok(buffer.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// The one async sink type of the tests (a generic function is measured by its best single instantiation).
#[derive(Clone, Copy, PartialEq)]
pub enum Mode {
    Slow,
    FailWrite,
    ZeroWrite,
    FailFlush,
    FailShutdown,
}

/// Async sink that is `Pending` on every other call and takes at most `max` bytes per write. What it received is
/// observable through the handles taken before it is boxed.
pub struct SlowSink {
    out: Arc<Mutex<Vec<u8>>>,
    shut: Arc<AtomicBool>,
    max: usize,
    mode: Mode,
    toggle: bool,
}

impl SlowSink {
    pub fn new(mode: Mode, max: usize) -> (Self, Arc<Mutex<Vec<u8>>>, Arc<AtomicBool>) {
        let (out, shut) = (Arc::new(Mutex::new(Vec::new())), Arc::new(AtomicBool::new(false)));
        (SlowSink { out: out.clone(), shut: shut.clone(), max, mode, toggle: false }, out, shut)
    }

    fn pend(&mut self, cx: &mut Context<'_>) -> bool {
        self.toggle = !self.toggle;
        if self.toggle {
            cx.waker().wake_by_ref();
        }
        self.toggle
    }
}

fn other(message: &str) -> std::io::Error {
    std::io::Error::other(message.to_string())
}

impl AsyncWrite for SlowSink {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buffer: &[u8]) -> Poll<std::io::Result<usize>> {
        match self.mode {
            Mode::FailWrite => return Poll::Ready(Err(other("disk full"))),
            Mode::ZeroWrite => return Poll::Ready(Ok(0)),
            _ => {}
        }
        if self.pend(cx) {
            return Poll::Pending;
        }
        let n = buffer.len().min(self.max);
        self.out.lock().unwrap().extend_from_slice(&buffer[..n]);
        Poll::Ready(Ok(n))
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        if self.mode == Mode::FailFlush {
            return Poll::Ready(Err(other("flush failed")));
        }
        if self.pend(cx) {
            return Poll::Pending;
        }
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        self.shut.store(true, Ordering::SeqCst);
        if self.mode == Mode::FailShutdown {
            return Poll::Ready(Err(other("shutdown failed")));
        }
        Poll::Ready(Ok(()))
    }
}

pub type Writer = Box<dyn AsyncWrite + Send + Unpin>;

pub fn decrypting(sink: SlowSink) -> Writer {
    decrypt_writer(sink, open_cfg()).unwrap()
}
