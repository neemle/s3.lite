use std::io::Read;
use crate::internal::hash::reader::AnyReader;

// Plain io.Reader (neither *Reader nor Tagger).
pub struct PlainReader(pub Box<dyn Read + Send>);

impl Read for PlainReader {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.0.read(buffer)
    }
}

impl AnyReader for PlainReader {}

#[cfg(test)]
#[path = "plain_reader_tests.rs"]
mod plain_reader_tests;
