//! PORT OF go-src/internal/hash/crc.go (223 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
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

        match self.Type.Base() {
            ChecksumCRC32 => {
                let v = crc32Combine(crc32_IEEE, u32::from_be_bytes(self.Raw[..4].try_into().unwrap()), u32::from_be_bytes(other.Raw[..4].try_into().unwrap()), size);
                self.Raw[..4].copy_from_slice(&v.to_be_bytes());
            }
            ChecksumCRC32C => {
                let v = crc32Combine(crc32_Castagnoli, u32::from_be_bytes(self.Raw[..4].try_into().unwrap()), u32::from_be_bytes(other.Raw[..4].try_into().unwrap()), size);
                self.Raw[..4].copy_from_slice(&v.to_be_bytes());
            }
            ChecksumCRC64NVME => {
                let v = crc64Combine(crc64NVMEPolynomial.reverse_bits(), u64::from_be_bytes(self.Raw[..8].try_into().unwrap()), u64::from_be_bytes(other.Raw[..8].try_into().unwrap()), size);
                self.Raw[..8].copy_from_slice(&v.to_be_bytes());
            }
            _ => {
                return Err(anyhow!("unknown checksum type: {}", self.Type.String()));
            }
        }
        self.Encoded = base64::engine::general_purpose::STANDARD.encode(&self.Raw);
        Ok(())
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

// crc32Combine returns the combined CRC-32 hash value of the two passed CRC-32
// hash values crc1 and crc2. poly represents the generator polynomial
// and len2 specifies the byte length that the crc2 hash covers.
pub fn crc32Combine(poly: u32, crc1: u32, crc2: u32, len2: i64) -> u32 {
    let mut len2 = len2;
    // degenerate case (also disallow negative lengths)
    if len2 <= 0 {
        return crc1;
    }

    let mut even = vec![0u64; 32]; // even-power-of-two zeros operator
    let mut odd = vec![0u64; 32]; // odd-power-of-two zeros operator

    // put operator for one zero bit in odd
    odd[0] = poly as u64; // CRC-32 polynomial
    let mut row: u64 = 1;
    for n in 1..32 {
        odd[n] = row;
        row <<= 1;
    }

    // put operator for two zero bits in even
    gf2MatrixSquare(&mut even, &odd);

    // put operator for four zero bits in odd
    gf2MatrixSquare(&mut odd, &even);

    // apply len2 zeros to crc1 (first square will put the operator for one
    // zero byte, eight zero bits, in even)
    let mut crc1n = crc1 as u64;
    loop {
        // apply zeros operator for this bit of len2
        gf2MatrixSquare(&mut even, &odd);
        if len2 & 1 != 0 {
            crc1n = gf2MatrixTimes(&even, crc1n);
        }
        len2 >>= 1;

        // if no more bits set, then done
        if len2 == 0 {
            break;
        }

        // another iteration of the loop with odd and even swapped
        gf2MatrixSquare(&mut odd, &even);
        if len2 & 1 != 0 {
            crc1n = gf2MatrixTimes(&odd, crc1n);
        }
        len2 >>= 1;

        // if no more bits set, then done
        if len2 == 0 {
            break;
        }
    }

    // return combined crc
    crc1n ^= crc2 as u64;
    crc1n as u32
}

pub fn crc64Combine(poly: u64, crc1: u64, crc2: u64, len2: i64) -> u64 {
    let mut len2 = len2;
    // degenerate case (also disallow negative lengths)
    if len2 <= 0 {
        return crc1;
    }

    let mut even = vec![0u64; 64]; // even-power-of-two zeros operator
    let mut odd = vec![0u64; 64]; // odd-power-of-two zeros operator

    // put operator for one zero bit in odd
    odd[0] = poly; // CRC-64 polynomial
    let mut row: u64 = 1;
    for n in 1..64 {
        odd[n] = row;
        row <<= 1;
    }

    // put operator for two zero bits in even
    gf2MatrixSquare(&mut even, &odd);

    // put operator for four zero bits in odd
    gf2MatrixSquare(&mut odd, &even);

    // apply len2 zeros to crc1 (first square will put the operator for one
    // zero byte, eight zero bits, in even)
    let mut crc1n = crc1;
    loop {
        // apply zeros operator for this bit of len2
        gf2MatrixSquare(&mut even, &odd);
        if len2 & 1 != 0 {
            crc1n = gf2MatrixTimes(&even, crc1n);
        }
        len2 >>= 1;

        // if no more bits set, then done
        if len2 == 0 {
            break;
        }

        // another iteration of the loop with odd and even swapped
        gf2MatrixSquare(&mut odd, &even);
        if len2 & 1 != 0 {
            crc1n = gf2MatrixTimes(&odd, crc1n);
        }
        len2 >>= 1;

        // if no more bits set, then done
        if len2 == 0 {
            break;
        }
    }

    // return combined crc
    crc1n ^= crc2;
    crc1n
}
