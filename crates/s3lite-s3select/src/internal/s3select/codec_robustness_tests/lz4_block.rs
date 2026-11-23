use crate::internal::s3select::lz4frame::checksum_zero;
use crate::internal::s3select::{Bzip2Reader, Lz4Reader, ZstdReader, gzip_new_reader};
use std::io::{Cursor, Read, Write};
use crate::internal::s3select::codec_robustness_tests::decode_lz4::lz4_length_extension;

/// An LZ4 block under construction: its bytes and what it decodes to.
pub(in super::super) struct Lz4Block {
    pub(super) bytes: Vec<u8>,
    pub(super) produced: Vec<u8>,
}

impl Lz4Block {
pub(crate) fn new() -> Self {
        Lz4Block { bytes: Vec::new(), produced: Vec::new() }
    }

/// `literals`, then `length` bytes copied from `offset` bytes back (the bytes before this block are `history`).
    pub(crate) fn sequence(mut self, history: &[u8], literals: &[u8], offset: usize, length: usize) -> Self {
        self.bytes.push((literals.len().min(15) as u8) << 4 | (length - 4).min(15) as u8);
        lz4_length_extension(&mut self.bytes, literals.len());
        self.bytes.extend_from_slice(literals);
        self.produced.extend_from_slice(literals);
        self.bytes.extend_from_slice(&(offset as u16).to_le_bytes());
        lz4_length_extension(&mut self.bytes, length - 4);
        for _ in 0..length {
            let source = history.len() + self.produced.len() - offset;
            let byte = if source < history.len() { history[source] } else { self.produced[source - history.len()] };
            self.produced.push(byte);
        }
        self
    }

/// The closing sequence: literals only. Returns (block, what it decodes to).
    pub(crate) fn finish(mut self, literals: &[u8]) -> (Vec<u8>, Vec<u8>) {
        self.bytes.push((literals.len().min(15) as u8) << 4);
        lz4_length_extension(&mut self.bytes, literals.len());
        self.bytes.extend_from_slice(literals);
        self.produced.extend_from_slice(literals);
        (self.bytes, self.produced)
    }
}
