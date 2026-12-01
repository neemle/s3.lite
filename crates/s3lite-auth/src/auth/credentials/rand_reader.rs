use rand::TryRng as _;
use std::io::Read;

/// crypto/rand.Reader
pub(super) struct RandReader;

impl Read for RandReader {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        rand::rngs::SysRng.try_fill_bytes(buffer).map(|()| buffer.len()).map_err(std::io::Error::other)
    }
}
#[cfg(test)]
#[path = "rand_reader_tests.rs"]
mod rand_reader_tests;
