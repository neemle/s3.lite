//! vendor shim `blake2b` (owner: G3) -- stand-in for golang.org/x/crypto/blake2b (pure-Rust implementation, RFC 7693).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;

pub const BlockSize: usize = 128;
pub const Size: usize = 64;
pub const Size384: usize = 48;
pub const Size256: usize = 32;

const IV: [u64; 8] = [
    0x6a09e667f3bcc908, 0xbb67ae8584caa73b, 0x3c6ef372fe94f82b, 0xa54ff53a5f1d36f1,
    0x510e527fade682d1, 0x9b05688c2b3e6c1f, 0x1f83d9abfb41bd6b, 0x5be0cd19137e2179,
];

const SIGMA: [[usize; 16]; 10] = [
    [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15],
    [14, 10, 4, 8, 9, 15, 13, 6, 1, 12, 0, 2, 11, 7, 5, 3],
    [11, 8, 12, 0, 5, 2, 15, 13, 10, 14, 3, 6, 7, 1, 9, 4],
    [7, 9, 3, 1, 13, 12, 11, 14, 2, 6, 5, 10, 4, 0, 15, 8],
    [9, 0, 5, 7, 2, 4, 10, 15, 14, 1, 11, 12, 6, 8, 3, 13],
    [2, 12, 6, 10, 0, 11, 8, 3, 4, 13, 7, 5, 15, 14, 1, 9],
    [12, 5, 1, 15, 14, 13, 4, 10, 0, 7, 6, 3, 9, 2, 8, 11],
    [13, 11, 7, 14, 12, 1, 3, 9, 5, 0, 15, 4, 8, 6, 2, 10],
    [6, 15, 14, 9, 11, 3, 0, 8, 12, 2, 13, 7, 1, 4, 10, 5],
    [10, 2, 8, 4, 7, 6, 1, 5, 15, 11, 9, 14, 3, 12, 13, 0],
];

#[inline(always)]
fn G(v: &mut [u64; 16], a: usize, b: usize, c: usize, d: usize, x: u64, y: u64) {
    v[a] = v[a].wrapping_add(v[b]).wrapping_add(x);
    v[d] = (v[d] ^ v[a]).rotate_right(32);
    v[c] = v[c].wrapping_add(v[d]);
    v[b] = (v[b] ^ v[c]).rotate_right(24);
    v[a] = v[a].wrapping_add(v[b]).wrapping_add(y);
    v[d] = (v[d] ^ v[a]).rotate_right(16);
    v[c] = v[c].wrapping_add(v[d]);
    v[b] = (v[b] ^ v[c]).rotate_right(63);
}

fn compress(h: &mut [u64; 8], block: &[u8; BlockSize], t: u128, last: bool) {
    let mut m = [0u64; 16];
    for i in 0..16 {
        m[i] = u64::from_le_bytes(block[i * 8..i * 8 + 8].try_into().unwrap());
    }
    let mut v = [0u64; 16];
    v[..8].copy_from_slice(h);
    v[8..].copy_from_slice(&IV);
    v[12] ^= t as u64;
    v[13] ^= (t >> 64) as u64;
    if last {
        v[14] = !v[14];
    }
    for r in 0..12 {
        let s = &SIGMA[r % 10];
        G(&mut v, 0, 4, 8, 12, m[s[0]], m[s[1]]);
        G(&mut v, 1, 5, 9, 13, m[s[2]], m[s[3]]);
        G(&mut v, 2, 6, 10, 14, m[s[4]], m[s[5]]);
        G(&mut v, 3, 7, 11, 15, m[s[6]], m[s[7]]);
        G(&mut v, 0, 5, 10, 15, m[s[8]], m[s[9]]);
        G(&mut v, 1, 6, 11, 12, m[s[10]], m[s[11]]);
        G(&mut v, 2, 7, 8, 13, m[s[12]], m[s[13]]);
        G(&mut v, 3, 4, 9, 14, m[s[14]], m[s[15]]);
    }
    for i in 0..8 {
        h[i] ^= v[i] ^ v[i + 8];
    }
}

// Digest is the streaming BLAKE2b state (implements Go's hash.Hash).
#[derive(Clone)]
pub struct Digest {
    h: [u64; 8],
    t: u128,
    buf: [u8; BlockSize],
    blen: usize,
    outlen: usize,
    key: Vec<u8>,
}

impl Digest {
    fn new(outlen: usize, key: &[u8]) -> Digest {
        let mut d = Digest { h: IV, t: 0, buf: [0u8; BlockSize], blen: 0, outlen, key: key.to_vec() };
        d.init();
        d
    }

    fn init(&mut self) {
        self.h = IV;
        self.h[0] ^= 0x01010000 ^ ((self.key.len() as u64) << 8) ^ (self.outlen as u64);
        self.t = 0;
        self.blen = 0;
        self.buf = [0u8; BlockSize];
        if !self.key.is_empty() {
            let key = self.key.clone();
            self.buf[..key.len()].copy_from_slice(&key);
            self.blen = BlockSize;
        }
    }

    // Write adds more data to the running hash. It never returns an error.
    pub fn Write(&mut self, p: &[u8]) -> usize {
        let mut data = p;
        while !data.is_empty() {
            if self.blen == BlockSize {
                self.t += BlockSize as u128;
                let blk = self.buf;
                compress(&mut self.h, &blk, self.t, false);
                self.blen = 0;
            }
            let n = std::cmp::min(BlockSize - self.blen, data.len());
            self.buf[self.blen..self.blen + n].copy_from_slice(&data[..n]);
            self.blen += n;
            data = &data[n..];
        }
        p.len()
    }

    // Sum appends the current hash to b and returns the resulting slice.
    pub fn Sum(&self, b: Vec<u8>) -> Vec<u8> {
        let mut h = self.h;
        let mut blk = self.buf;
        for i in self.blen..BlockSize {
            blk[i] = 0;
        }
        let t = self.t + self.blen as u128;
        compress(&mut h, &blk, t, true);
        let mut out = b;
        let mut full = [0u8; 64];
        for i in 0..8 {
            full[i * 8..i * 8 + 8].copy_from_slice(&h[i].to_le_bytes());
        }
        out.extend_from_slice(&full[..self.outlen]);
        out
    }

    // Reset resets the Hash to its initial state.
    pub fn Reset(&mut self) {
        self.init();
    }

    // Size returns the number of bytes Sum will return.
    pub fn Size(&self) -> usize {
        self.outlen
    }

    // BlockSize returns the hash's underlying block size.
    pub fn BlockSize(&self) -> usize {
        BlockSize
    }
}

impl std::io::Write for Digest {
    fn write(&mut self, p: &[u8]) -> std::io::Result<usize> {
        Ok(Digest::Write(self, p))
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

// hash.Hash (Go-named methods) -- boxed form used by callers (cmd/bitrot.rs).
// TODO(port): signatures must match the trait finally defined in crate::vendor::hash (G1).
impl crate::vendor::hash::Hash for Digest {
    fn Write(&mut self, p: &[u8]) -> Result<usize> {
        Ok(Digest::Write(self, p))
    }
    fn Sum(&self, b: &[u8]) -> Vec<u8> {
        Digest::Sum(self, b.to_vec())
    }
    fn Reset(&mut self) {
        Digest::Reset(self)
    }
    fn Size(&self) -> usize {
        Digest::Size(self)
    }
    fn BlockSize(&self) -> usize {
        Digest::BlockSize(self)
    }
}

fn newDigest(size: usize, key: Option<&[u8]>) -> Result<Digest> {
    let key = key.unwrap_or(&[]);
    if key.len() > Size {
        bail!("blake2b: invalid key size");
    }
    Ok(Digest::new(size, key))
}

// New512 returns a new hash.Hash computing the BLAKE2b-512 checksum. A non-empty key turns the hash into a MAC.
pub fn New512(key: Option<&[u8]>) -> Result<Box<dyn crate::vendor::hash::Hash>> {
    Ok(Box::new(newDigest(Size, key)?))
}

// New384 returns a new hash.Hash computing the BLAKE2b-384 checksum.
pub fn New384(key: Option<&[u8]>) -> Result<Box<dyn crate::vendor::hash::Hash>> {
    Ok(Box::new(newDigest(Size384, key)?))
}

// New256 returns a new hash.Hash computing the BLAKE2b-256 checksum.
pub fn New256(key: Option<&[u8]>) -> Result<Box<dyn crate::vendor::hash::Hash>> {
    Ok(Box::new(newDigest(Size256, key)?))
}

// New returns a new hash.Hash computing the BLAKE2b checksum with a custom length (1..=64).
pub fn New(size: usize, key: Option<&[u8]>) -> Result<Box<dyn crate::vendor::hash::Hash>> {
    if size < 1 || size > Size {
        bail!("blake2b: invalid hash size");
    }
    Ok(Box::new(newDigest(size, key)?))
}

fn sum_n(data: &[u8], n: usize) -> Vec<u8> {
    let mut d = Digest::new(n, &[]);
    d.Write(data);
    d.Sum(Vec::new())
}

// Sum512 returns the BLAKE2b-512 checksum of the data.
pub fn Sum512(data: &[u8]) -> [u8; Size] {
    let mut out = [0u8; Size];
    out.copy_from_slice(&sum_n(data, Size));
    out
}

// Sum384 returns the BLAKE2b-384 checksum of the data.
pub fn Sum384(data: &[u8]) -> [u8; Size384] {
    let mut out = [0u8; Size384];
    out.copy_from_slice(&sum_n(data, Size384));
    out
}

// Sum256 returns the BLAKE2b-256 checksum of the data.
pub fn Sum256(data: &[u8]) -> [u8; Size256] {
    let mut out = [0u8; Size256];
    out.copy_from_slice(&sum_n(data, Size256));
    out
}
