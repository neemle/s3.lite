//! vendor shim `md5` (owner: G1) -- stand-in for Go crypto/md5 (and the RustCrypto `md-5` crate, whose items are re-exported
//! so callers doing `md5::Md5::new()` + `use md5::Digest` keep working).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;

pub use ::md5::{Digest, Md5};

/// The size of an MD5 checksum in bytes.
pub const Size: usize = 16;

/// The blocksize of MD5 in bytes.
pub const BlockSize: usize = 64;

/// Hash is the Go hash.Hash returned by md5.New(): implements io.Writer plus Sum/Reset/Size/BlockSize.
#[derive(Clone, Default)]
pub struct Hash {
    h: Md5,
}

/// New returns a new hash.Hash computing the MD5 checksum.
pub fn New() -> Hash {
    Hash { h: Md5::new() }
}

/// Sum returns the MD5 checksum of the data.
pub fn Sum(data: &[u8]) -> [u8; 16] {
    let mut h = Md5::new();
    h.update(data);
    let r = h.finalize();
    let mut out = [0u8; 16];
    out.copy_from_slice(&r);
    out
}

impl Hash {
    /// Write adds more data to the running hash.
    pub fn Write(&mut self, p: &[u8]) -> Result<usize> {
        self.h.update(p);
        Ok(p.len())
    }

    /// Sum appends the current hash to b (or returns just the hash when None) and returns the resulting slice.
    /// It does not change the underlying hash state.
    pub fn Sum(&self, b: Option<&[u8]>) -> Vec<u8> {
        let mut out = b.map(|x| x.to_vec()).unwrap_or_default();
        out.extend_from_slice(&self.h.clone().finalize());
        out
    }

    /// Reset resets the Hash to its initial state.
    pub fn Reset(&mut self) {
        self.h = Md5::new();
    }

    /// Size returns the number of bytes Sum will return.
    pub fn Size(&self) -> usize {
        Size
    }

    /// BlockSize returns the hash's underlying block size.
    pub fn BlockSize(&self) -> usize {
        BlockSize
    }
}

impl std::io::Write for Hash {
    fn write(&mut self, p: &[u8]) -> std::io::Result<usize> {
        self.h.update(p);
        Ok(p.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl tokio::io::AsyncWrite for Hash {
    fn poll_write(
        mut self: std::pin::Pin<&mut Self>,
        _cx: &mut std::task::Context<'_>,
        buf: &[u8],
    ) -> std::task::Poll<std::io::Result<usize>> {
        self.h.update(buf);
        std::task::Poll::Ready(Ok(buf.len()))
    }
    fn poll_flush(self: std::pin::Pin<&mut Self>, _cx: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
        std::task::Poll::Ready(Ok(()))
    }
    fn poll_shutdown(self: std::pin::Pin<&mut Self>, _cx: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
        std::task::Poll::Ready(Ok(()))
    }
}
