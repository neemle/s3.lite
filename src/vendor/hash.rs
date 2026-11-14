//! vendor shim `hash` (owner: G1) -- Go `hash` package: `Hash`, `Hash32`, `Hash64` interfaces.
//!
//! Implementors (sha256, blake2b, highwayhash, md5, crc32 ... shims) implement `Hash` directly, or wrap a
//! RustCrypto digest with `DigestHash`. `Box<dyn Hash>` is `Send` (the trait requires it).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;

/// hash.Hash: common interface implemented by all hash functions (also an io.Writer).
pub trait Hash: Send {
    /// Write (via the embedded io.Writer interface) adds more data to the running hash. It never returns an error.
    fn Write(&mut self, p: &[u8]) -> Result<usize>;
    /// Sum appends the current hash to b and returns the resulting slice. It does not change the underlying hash state.
    fn Sum(&self, b: &[u8]) -> Vec<u8>;
    /// Reset resets the Hash to its initial state.
    fn Reset(&mut self);
    /// Size returns the number of bytes Sum will return.
    fn Size(&self) -> usize;
    /// BlockSize returns the hash's underlying block size.
    fn BlockSize(&self) -> usize;
}

/// hash.Hash32: a 32-bit hash function.
pub trait Hash32: Hash {
    fn Sum32(&self) -> u32;
}

/// hash.Hash64: a 64-bit hash function.
pub trait Hash64: Hash {
    fn Sum64(&self) -> u64;
}

/// `Box<dyn Hash>` is usable as a `std::io::Write` (Go: hash.Hash is an io.Writer, e.g. for io.Copy).
impl std::io::Write for Box<dyn Hash> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        Hash::Write(&mut **self, buf).map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e.to_string()))
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl<H: Hash + ?Sized> Hash for Box<H> {
    fn Write(&mut self, p: &[u8]) -> Result<usize> {
        (**self).Write(p)
    }
    fn Sum(&self, b: &[u8]) -> Vec<u8> {
        (**self).Sum(b)
    }
    fn Reset(&mut self) {
        (**self).Reset()
    }
    fn Size(&self) -> usize {
        (**self).Size()
    }
    fn BlockSize(&self) -> usize {
        (**self).BlockSize()
    }
}

/// Adapter turning any cloneable RustCrypto `Digest` (sha2, sha1, md-5, ...) into a Go `hash.Hash`.
#[derive(Clone)]
pub struct DigestHash<D: sha2::digest::Digest + Clone + Send> {
    fresh: D,
    cur: D,
    blockSize: usize,
}

impl<D: sha2::digest::Digest + Clone + Send> DigestHash<D> {
    /// `blockSize` is the algorithm's block size in bytes (64 for sha256/md5/sha1, 128 for sha512).
    pub fn new(blockSize: usize) -> Self {
        let d = D::new();
        DigestHash { fresh: d.clone(), cur: d, blockSize }
    }
}

impl<D: sha2::digest::Digest + Clone + Send> Hash for DigestHash<D> {
    fn Write(&mut self, p: &[u8]) -> Result<usize> {
        sha2::digest::Digest::update(&mut self.cur, p);
        Ok(p.len())
    }
    fn Sum(&self, b: &[u8]) -> Vec<u8> {
        let mut out = b.to_vec();
        out.extend_from_slice(&sha2::digest::Digest::finalize(self.cur.clone()));
        out
    }
    fn Reset(&mut self) {
        self.cur = self.fresh.clone();
    }
    fn Size(&self) -> usize {
        <D as sha2::digest::Digest>::output_size()
    }
    fn BlockSize(&self) -> usize {
        self.blockSize
    }
}

/// Adapter for hashes implemented over `std::hash::Hasher`-like 64-bit state (Hash64).
pub struct FnHash64<S: Clone + Send> {
    pub state: S,
    pub init: S,
    pub update: fn(&mut S, &[u8]),
    pub finish: fn(&S) -> u64,
    pub blockSize: usize,
}

impl<S: Clone + Send> Hash for FnHash64<S> {
    fn Write(&mut self, p: &[u8]) -> Result<usize> {
        (self.update)(&mut self.state, p);
        Ok(p.len())
    }
    fn Sum(&self, b: &[u8]) -> Vec<u8> {
        let mut out = b.to_vec();
        out.extend_from_slice(&(self.finish)(&self.state).to_be_bytes());
        out
    }
    fn Reset(&mut self) {
        self.state = self.init.clone();
    }
    fn Size(&self) -> usize {
        8
    }
    fn BlockSize(&self) -> usize {
        self.blockSize
    }
}

impl<S: Clone + Send> Hash64 for FnHash64<S> {
    fn Sum64(&self) -> u64 {
        (self.finish)(&self.state)
    }
}
