use crate::internal::s3select::gzip_new_reader;
use flate2::write::{DeflateEncoder, GzEncoder};
use flate2::Compression;
use std::io::{Cursor, Read, Write};

// ---- a source that fails

/// Interrupts every third read and fails for good after `limit` bytes.
pub(super) struct Flaky {
    pub(super) bytes: Cursor<Vec<u8>>,
    pub(super) limit: usize,
    pub(super) calls: usize,
}

impl Read for Flaky {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.calls += 1;
        if self.calls % 3 == 0 {
            return Err(std::io::ErrorKind::Interrupted.into());
        }
        let position = self.bytes.position() as usize;
        let left = self.limit.min(self.bytes.get_ref().len()).saturating_sub(position);
        if left == 0 {
            // the end of the bytes is the end of the source; a limit before it is a failure
            return if position >= self.bytes.get_ref().len() { Ok(0) } else { Err(std::io::Error::other("the source failed")) };
        }
        let take = buffer.len().min(left).min(5);
        self.bytes.read(&mut buffer[..take])
    }
}
