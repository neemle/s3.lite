use crate::internal::s3select::gzip_new_reader;
use flate2::write::{DeflateEncoder, GzEncoder};
use flate2::Compression;
use std::io::{Cursor, Read, Write};

// ---- a deflate stream written by hand

pub(super) struct Bits {
    pub(super) bytes: Vec<u8>,
    pub(super) accumulator: u64,
    pub(super) count: u32,
}

impl Bits {
pub(super) fn new() -> Bits {
        Bits { bytes: Vec::new(), accumulator: 0, count: 0 }
    }

pub(super) fn put(&mut self, value: u32, n: u32) {
        self.accumulator |= (value as u64) << self.count;
        self.count += n;
        while self.count >= 8 {
            self.bytes.push(self.accumulator as u8);
            self.accumulator >>= 8;
            self.count -= 8;
        }
    }

/// A Huffman code goes out with its most significant bit first.
    pub(super) fn code(&mut self, code: u32, length: u32) {
        let reversed = (0..length).fold(0, |reversed, i| reversed | ((code >> i) & 1) << (length - 1 - i));
        self.put(reversed, length);
    }

pub(super) fn finish(mut self) -> Vec<u8> {
        if self.count > 0 {
            self.bytes.push(self.accumulator as u8);
        }
        self.bytes
    }
}
