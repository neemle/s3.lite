//! vendor shim `highwayhash` (owner: G3) -- stand-in for github.com/minio/highwayhash.
//! Backed by the `highway` crate (HighwayHash 256 bit; output = 4 little endian u64 words, as in Go).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;
use highway::{HighwayHash as _, HighwayHasher, Key};

/// Size is the size of HighwayHash-256 checksums in bytes.
pub const Size: usize = 32;
/// Size128 / Size64
pub const Size128: usize = 16;
pub const Size64: usize = 8;

fn keyFromBytes(key: &[u8]) -> Result<Key> {
    if key.len() != Size {
        return Err(anyhow!("highwayhash: invalid key size {}", key.len()));
    }
    let mut k = [0u64; 4];
    for i in 0..4 {
        k[i] = u64::from_le_bytes(key[i * 8..i * 8 + 8].try_into().unwrap());
    }
    Ok(Key(k))
}

/// digest - streaming HighwayHash with 256 / 128 / 64 bit output (hash.Hash).
#[derive(Clone)]
pub struct digest {
    key: Key,
    h: HighwayHasher,
    size: usize,
}

impl digest {
    fn finish(&self) -> Vec<u8> {
        let h = self.h.clone();
        let mut out = Vec::with_capacity(self.size);
        match self.size {
            Size => {
                for w in h.finalize256() {
                    out.extend_from_slice(&w.to_le_bytes());
                }
            }
            Size128 => {
                for w in h.finalize128() {
                    out.extend_from_slice(&w.to_le_bytes());
                }
            }
            _ => out.extend_from_slice(&h.finalize64().to_le_bytes()),
        }
        out
    }

    /// Write adds data to the running hash. Never returns an error.
    pub fn Write(&mut self, p: &[u8]) -> Result<usize> {
        self.h.append(p);
        Ok(p.len())
    }

    /// Sum appends the current hash to b and returns the resulting slice.
    pub fn Sum(&self, b: &[u8]) -> Vec<u8> {
        let mut out = b.to_vec();
        out.extend_from_slice(&self.finish());
        out
    }

    /// Reset resets the Hash to its initial state.
    pub fn Reset(&mut self) {
        self.h = HighwayHasher::new(self.key);
    }

    /// Size returns the number of bytes Sum will return.
    pub fn Size(&self) -> usize {
        self.size
    }

    /// BlockSize returns the hash's underlying block size.
    pub fn BlockSize(&self) -> usize {
        32
    }
}

// hash.Hash
// TODO(port): signature follows the guess `Write(&mut self,&[u8])->Result<usize>`, `Sum(&self,&[u8])->Vec<u8>`,
// `Reset(&mut self)`, `Size(&self)->usize`, `BlockSize(&self)->usize`; adjust to vendor::hash::Hash once it exists.
impl crate::vendor::hash::Hash for digest {
    fn Write(&mut self, p: &[u8]) -> Result<usize> {
        digest::Write(self, p)
    }
    fn Sum(&self, b: &[u8]) -> Vec<u8> {
        digest::Sum(self, b)
    }
    fn Reset(&mut self) {
        digest::Reset(self)
    }
    fn Size(&self) -> usize {
        digest::Size(self)
    }
    fn BlockSize(&self) -> usize {
        digest::BlockSize(self)
    }
}

/// New returns a hash.Hash computing the HighwayHash-256 checksum.
/// It returns a non-nil error if the key is not 32 bytes long.
pub fn New(key: &[u8]) -> Result<Box<dyn crate::vendor::hash::Hash>> {
    Ok(Box::new(New256(key)?))
}

/// New256 returns the concrete HighwayHash-256 digest.
pub fn New256(key: &[u8]) -> Result<digest> {
    let k = keyFromBytes(key)?;
    Ok(digest { key: k, h: HighwayHasher::new(k), size: Size })
}

/// New128 returns a HighwayHash-128 digest.
pub fn New128(key: &[u8]) -> Result<digest> {
    let k = keyFromBytes(key)?;
    Ok(digest { key: k, h: HighwayHasher::new(k), size: Size128 })
}

/// New64 returns a HighwayHash-64 digest.
pub fn New64(key: &[u8]) -> Result<digest> {
    let k = keyFromBytes(key)?;
    Ok(digest { key: k, h: HighwayHasher::new(k), size: Size64 })
}

/// Sum computes the HighwayHash-256 checksum of data.
pub fn Sum(data: &[u8], key: &[u8]) -> Result<[u8; 32]> {
    let k = keyFromBytes(key)?;
    let mut out = [0u8; 32];
    for (i, w) in HighwayHasher::new(k).hash256(data).iter().enumerate() {
        out[i * 8..i * 8 + 8].copy_from_slice(&w.to_le_bytes());
    }
    Ok(out)
}

/// Sum128 computes the HighwayHash-128 checksum of data.
pub fn Sum128(data: &[u8], key: &[u8]) -> Result<[u8; 16]> {
    let k = keyFromBytes(key)?;
    let mut out = [0u8; 16];
    for (i, w) in HighwayHasher::new(k).hash128(data).iter().enumerate() {
        out[i * 8..i * 8 + 8].copy_from_slice(&w.to_le_bytes());
    }
    Ok(out)
}

/// Sum64 computes the HighwayHash-64 checksum of data.
pub fn Sum64(data: &[u8], key: &[u8]) -> Result<[u8; 8]> {
    let k = keyFromBytes(key)?;
    Ok(HighwayHasher::new(k).hash64(data).to_le_bytes())
}
