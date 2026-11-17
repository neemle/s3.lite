//! PORT OF go-src/internal/hash/crc.go (223 lines)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use base64::Engine as _;

// hash/crc32 constants
pub const crc32_IEEE: u32 = 0xedb88320;
pub const crc32_Castagnoli: u32 = 0x82f63b78;

impl Checksum {
    // AddPart will merge a part checksum into the current,
    // as if the content of each was appended.
    // The size of the content that produced the second checksum must be provided.
    // Not all checksum types can be merged, use the CanMerge method to check.
    // Checksum types must match.
    pub fn AddPart(&mut self, other: Checksum, size: i64) -> Result<()> {
        if !other.Type.CanMerge() {
            return Err(anyhow!("checksum type cannot be merged"));
        }
        if !self.Type.Is(other.Type.Base()) {
            return Err(anyhow!("checksum type does not match got {} and {}", self.Type.String(), other.Type.String()));
        }
        // If never set, just add first checksum.
        // This must happen before the zero size check below, otherwise an object
        // with no content at all never seeds the accumulator and ends up with no
        // checksum instead of the checksum of zero bytes.
        if self.Raw.len() == 0 {
            self.Raw = other.Raw;
            self.Encoded = other.Encoded;
            return Ok(());
        }
        // Appending zero bytes leaves the checksum unchanged.
        if size == 0 {
            return Ok(());
        }
        if !self.Valid() {
            return Err(anyhow!("invalid base checksum"));
        }
        if !other.Valid() {
            return Err(anyhow!("invalid part checksum"));
        }

        self.combineRaw(&other, size)?;
        self.Encoded = base64::engine::general_purpose::STANDARD.encode(&self.Raw);
        Ok(())
    }
}

impl Checksum {
    // combineRaw merges the raw CRC of other into self.Raw, as if the content of other was appended.
    fn combineRaw(&mut self, other: &Checksum, size: i64) -> Result<()> {
        match self.Type.Base() {
            ChecksumCRC32 => self.combineRaw32(crc32_IEEE, other, size),
            ChecksumCRC32C => self.combineRaw32(crc32_Castagnoli, other, size),
            ChecksumCRC64NVME => {
                let crc1 = u64::from_be_bytes(self.Raw[..8].try_into().unwrap());
                let crc2 = u64::from_be_bytes(other.Raw[..8].try_into().unwrap());
                let v = crc64Combine(crc64NVMEPolynomial.reverse_bits(), crc1, crc2, size);
                self.Raw[..8].copy_from_slice(&v.to_be_bytes());
            }
            _ => {
                return Err(anyhow!("unknown checksum type: {}", self.Type.String()));
            }
        }
        Ok(())
    }

    // combineRaw32 merges a 32 bit CRC with the generator polynomial poly.
    fn combineRaw32(&mut self, poly: u32, other: &Checksum, size: i64) {
        let crc1 = u32::from_be_bytes(self.Raw[..4].try_into().unwrap());
        let crc2 = u32::from_be_bytes(other.Raw[..4].try_into().unwrap());
        let v = crc32Combine(poly, crc1, crc2, size);
        self.Raw[..4].copy_from_slice(&v.to_be_bytes());
    }
}

pub const crc64NVMEPolynomial: u64 = 0xad93d23594c93659;

// crc64.MakeTable(bits.Reverse64(crc64NVMEPolynomial))
pub static crc64Table: std::sync::LazyLock<[u64; 256]> = std::sync::LazyLock::new(|| {
    // crc64.makeSlicingBy8Table's first table (simple table)
    let poly = crc64NVMEPolynomial.reverse_bits();
    let mut t = [0u64; 256];
    for i in 0..256 {
        let mut crc = i as u64;
        for _ in 0..8 {
            if crc & 1 == 1 {
                crc = (crc >> 1) ^ poly;
            } else {
                crc >>= 1;
            }
        }
        t[i] = crc;
    }
    t
});

// Following is ported from C to Go in 2016 by Justin Ruggles, with minimal alteration.
// Used uint for unsigned long. Used uint32 for input arguments in order to match
// the Go hash/crc32 package. zlib CRC32 combine (https://github.com/madler/zlib)
// Modified for hash/crc64 by Klaus Post, 2024.
pub fn gf2MatrixTimes(mat: &[u64], vec: u64) -> u64 {
    let mut vec = vec;
    let mut mat = mat;
    let mut sum: u64 = 0;

    while vec != 0 {
        if vec & 1 != 0 {
            sum ^= mat[0];
        }
        vec >>= 1;
        mat = &mat[1..];
    }
    sum
}

pub fn gf2MatrixSquare(square: &mut [u64], mat: &[u64]) {
    if square.len() != mat.len() {
        panic!("square matrix size mismatch");
    }
    for n in 0..mat.len() {
        square[n] = gf2MatrixTimes(mat, mat[n]);
    }
}

// zerosOperators returns the operators (even, odd) for four zero bits and two zero bits
// of a CRC of the given width with the generator polynomial poly.
fn zerosOperators(poly: u64, bits: usize) -> (Vec<u64>, Vec<u64>) {
    let mut even = vec![0u64; bits]; // even-power-of-two zeros operator
    let mut odd = vec![0u64; bits]; // odd-power-of-two zeros operator

    // put operator for one zero bit in odd
    odd[0] = poly; // CRC polynomial
    let mut row: u64 = 1;
    for n in 1..bits {
        odd[n] = row;
        row <<= 1;
    }

    // put operator for two zero bits in even
    gf2MatrixSquare(&mut even, &odd);

    // put operator for four zero bits in odd
    gf2MatrixSquare(&mut odd, &even);
    (even, odd)
}

// applyZeros applies the zeros operator for the lowest bit of len2 to crc and consumes that bit.
// It reports whether no more bits are set, i.e. whether the combination is done.
fn applyZeros(operator: &[u64], crc: &mut u64, len2: &mut i64) -> bool {
    if *len2 & 1 != 0 {
        *crc = gf2MatrixTimes(operator, *crc);
    }
    *len2 >>= 1;
    *len2 == 0
}

// crcCombine returns the combined hash value of the two CRC values crc1 and crc2 of the given
// bit width. poly represents the generator polynomial and len2 specifies the byte length that
// the crc2 hash covers.
fn crcCombine(poly: u64, bits: usize, crc1: u64, crc2: u64, len2: i64) -> u64 {
    let mut len2 = len2;
    // degenerate case (also disallow negative lengths)
    if len2 <= 0 {
        return crc1;
    }

    let (mut even, mut odd) = zerosOperators(poly, bits);

    // apply len2 zeros to crc1 (first square will put the operator for one
    // zero byte, eight zero bits, in even)
    let mut crc1n = crc1;
    loop {
        // apply zeros operator for this bit of len2
        gf2MatrixSquare(&mut even, &odd);
        if applyZeros(&even, &mut crc1n, &mut len2) {
            break;
        }

        // another iteration of the loop with odd and even swapped
        gf2MatrixSquare(&mut odd, &even);
        if applyZeros(&odd, &mut crc1n, &mut len2) {
            break;
        }
    }

    // return combined crc
    crc1n ^ crc2
}

// crc32Combine returns the combined CRC-32 hash value of the two passed CRC-32
// hash values crc1 and crc2. poly represents the generator polynomial
// and len2 specifies the byte length that the crc2 hash covers.
pub fn crc32Combine(poly: u32, crc1: u32, crc2: u32, len2: i64) -> u32 {
    crcCombine(poly as u64, 32, crc1 as u64, crc2 as u64, len2) as u32
}

pub fn crc64Combine(poly: u64, crc1: u64, crc2: u64, len2: i64) -> u64 {
    crcCombine(poly, 64, crc1, crc2, len2)
}
