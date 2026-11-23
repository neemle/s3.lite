use crate::internal::s3select::bzip2pb::bitstream::{
    BLOCK_MAGIC, BitWriter, EOS_MAGIC, find_trailing_magic_and_crc, scan, shift_right,
};
use crate::internal::s3select::bzip2pb::scanner::Scanner;
use crate::internal::s3select::bzip2pb::Bzip2Reader;
use std::io::{Cursor, Read};

/// A source that fails for good after `limit` bytes; every other read is interrupted.
pub(super) struct Flaky {
    pub(super) bytes: Cursor<Vec<u8>>,
    pub(super) limit: usize,
    pub(super) calls: usize,
}

impl Read for Flaky {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.calls += 1;
        if self.calls % 2 == 0 {
            return Err(std::io::ErrorKind::Interrupted.into());
        }
        let position = self.bytes.position() as usize;
        let end = self.limit.min(self.bytes.get_ref().len());
        if position >= end {
            return if position >= self.bytes.get_ref().len() { Ok(0) } else { Err(std::io::Error::other("the source failed")) };
        }
        let take = buffer.len().min(end - position).min(1000);
        self.bytes.read(&mut buffer[..take])
    }
}
