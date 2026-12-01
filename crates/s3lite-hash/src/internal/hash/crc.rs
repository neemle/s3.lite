//! PORT OF go-src/internal/hash/crc.go (223 lines)
#![warn(unused_must_use)]
use crate::internal::hash::checksum::{CHECKSUM_CRC32, CHECKSUM_CRC32_C, CHECKSUM_CRC64_NVME, Checksum};
use base64::Engine as _;
use anyhow::anyhow;
use crate::prelude::Result;


// hash/crc32 constants
pub const CRC32_IEEE: u32 = 0xedb88320;
pub const CRC32_CASTAGNOLI: u32 = 0x82f63b78;

impl Checksum {
    // AddPart will merge a part checksum into the current,
    // as if the content of each was appended.
    // The size of the content that produced the second checksum must be provided.
    // Not all checksum types can be merged, use the CanMerge method to check.
    // Checksum types must match.
    pub fn add_part(&mut self, other: Checksum, size: i64) -> Result<()> {
        if !other.type_.can_merge() {
            return Err(anyhow!("checksum type cannot be merged"));
        }
        if !self.type_.is(other.type_.base()) {
            return Err(anyhow!("checksum type does not match got {} and {}", self.type_.string(), other.type_.string()));
        }
        // If never set, just add first checksum.
        // This must happen before the zero size check below, otherwise an object
        // with no content at all never seeds the accumulator and ends up with no
        // checksum instead of the checksum of zero bytes.
        if self.raw.len() == 0 {
            self.raw = other.raw;
            self.encoded = other.encoded;
            return Ok(());
        }
        // Appending zero bytes leaves the checksum unchanged.
        if size == 0 {
            return Ok(());
        }
        if !self.valid() {
            return Err(anyhow!("invalid base checksum"));
        }
        if !other.valid() {
            return Err(anyhow!("invalid part checksum"));
        }

        self.combine_raw(&other, size)?;
        self.encoded = base64::engine::general_purpose::STANDARD.encode(&self.raw);
        Ok(())
    }
}

impl Checksum {
    /// Appends the checksum of a validated CRC part to this accumulator.
    ///
    /// The part and accumulator must have the same base algorithm (CRC32, CRC32C, or CRC64NVME).
    /// The part must have validated raw bytes, as returned by `new_checksum_string`, and the
    /// accumulator must be empty or have been initialized with a validated checksum.
    pub fn add_validated_crc_part(&mut self, part: &Checksum, size: i64) {
        if self.raw.is_empty() {
            self.raw.clone_from(&part.raw);
            self.encoded.clone_from(&part.encoded);
        } else if size != 0 {
            assert!(self.combine_raw(part, size).is_ok(), "expected a validated CRC accumulator");
            self.encoded = base64::engine::general_purpose::STANDARD.encode(&self.raw);
        }
    }

    // combineRaw merges the raw CRC of other into self.Raw, as if the content of other was appended.
    fn combine_raw(&mut self, other: &Checksum, size: i64) -> Result<()> {
        match self.type_.base() {
            CHECKSUM_CRC32 => self.combine_raw32(CRC32_IEEE, other, size),
            CHECKSUM_CRC32_C => self.combine_raw32(CRC32_CASTAGNOLI, other, size),
            CHECKSUM_CRC64_NVME => {
                let crc1 = u64::from_be_bytes(self.raw[..8].try_into().unwrap());
                let crc2 = u64::from_be_bytes(other.raw[..8].try_into().unwrap());
                let combined = crc64_combine(CRC64_NVME_POLYNOMIAL.reverse_bits(), crc1, crc2, size);
                self.raw[..8].copy_from_slice(&combined.to_be_bytes());
            }
            _ => {
                return Err(anyhow!("unknown checksum type: {}", self.type_.string()));
            }
        }
        Ok(())
    }

    // combineRaw32 merges a 32 bit CRC with the generator polynomial poly.
    fn combine_raw32(&mut self, poly: u32, other: &Checksum, size: i64) {
        let crc1 = u32::from_be_bytes(self.raw[..4].try_into().unwrap());
        let crc2 = u32::from_be_bytes(other.raw[..4].try_into().unwrap());
        let combined = crc32_combine(poly, crc1, crc2, size);
        self.raw[..4].copy_from_slice(&combined.to_be_bytes());
    }
}

pub const CRC64_NVME_POLYNOMIAL: u64 = 0xad93d23594c93659;

// crc64.MakeTable(bits.Reverse64(crc64NVMEPolynomial))
pub(crate) static CRC64_TABLE: std::sync::LazyLock<[u64; 256]> = std::sync::LazyLock::new(|| {
    // crc64.makeSlicingBy8Table's first table (simple table)
    let poly = CRC64_NVME_POLYNOMIAL.reverse_bits();
    let mut table = [0u64; 256];
    for i in 0..256 {
        let mut crc = i as u64;
        for _ in 0..8 {
            if crc & 1 == 1 {
                crc = (crc >> 1) ^ poly;
            } else {
                crc >>= 1;
            }
        }
        table[i] = crc;
    }
    table
});

// Following is ported from C to Go in 2016 by Justin Ruggles, with minimal alteration.
// Used uint for unsigned long. Used uint32 for input arguments in order to match
// the Go hash/crc32 package. zlib CRC32 combine (https://github.com/madler/zlib)
// Modified for hash/crc64 by Klaus Post, 2024.
pub(crate) fn gf2_matrix_times(mat: &[u64], vec: u64) -> u64 {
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

pub(crate) fn gf2_matrix_square(square: &mut [u64], mat: &[u64]) {
    for (slot, &row) in square.iter_mut().zip(mat) {
        *slot = gf2_matrix_times(mat, row);
    }
}

// zerosOperators returns the operators (even, odd) for four zero bits and two zero bits
// of a CRC of the given width with the generator polynomial poly.
fn zeros_operators(poly: u64, bits: usize) -> (Vec<u64>, Vec<u64>) {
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
    gf2_matrix_square(&mut even, &odd);

    // put operator for four zero bits in odd
    gf2_matrix_square(&mut odd, &even);
    (even, odd)
}

// applyZeros applies the zeros operator for the lowest bit of len2 to crc and consumes that bit.
// It reports whether no more bits are set, i.e. whether the combination is done.
fn apply_zeros(operator: &[u64], crc: &mut u64, len2: &mut i64) -> bool {
    if *len2 & 1 != 0 {
        *crc = gf2_matrix_times(operator, *crc);
    }
    *len2 >>= 1;
    *len2 == 0
}

// crcCombine returns the combined hash value of the two CRC values crc1 and crc2 of the given
// bit width. poly represents the generator polynomial and len2 specifies the byte length that
// the crc2 hash covers.
fn crc_combine(poly: u64, bits: usize, crc1: u64, crc2: u64, len2: i64) -> u64 {
    let mut len2 = len2;
    // degenerate case (also disallow negative lengths)
    if len2 <= 0 {
        return crc1;
    }

    let (mut even, mut odd) = zeros_operators(poly, bits);

    // apply len2 zeros to crc1 (first square will put the operator for one
    // zero byte, eight zero bits, in even)
    let mut crc1n = crc1;
    loop {
        // apply zeros operator for this bit of len2
        gf2_matrix_square(&mut even, &odd);
        if apply_zeros(&even, &mut crc1n, &mut len2) {
            break;
        }

        // another iteration of the loop with odd and even swapped
        gf2_matrix_square(&mut odd, &even);
        if apply_zeros(&odd, &mut crc1n, &mut len2) {
            break;
        }
    }

    // return combined crc
    crc1n ^ crc2
}

// crc32Combine returns the combined CRC-32 hash value of the two passed CRC-32
// hash values crc1 and crc2. poly represents the generator polynomial
// and len2 specifies the byte length that the crc2 hash covers.
pub fn crc32_combine(poly: u32, crc1: u32, crc2: u32, len2: i64) -> u32 {
    crc_combine(poly as u64, 32, crc1 as u64, crc2 as u64, len2) as u32
}

pub fn crc64_combine(poly: u64, crc1: u64, crc2: u64, len2: i64) -> u64 {
    crc_combine(poly, 64, crc1, crc2, len2)
}

#[cfg(test)]
#[path = "crc_tests.rs"]
mod crc_tests;
