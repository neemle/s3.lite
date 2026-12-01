use std::io::Read;
use crate::internal::hash::reader::AnyReader;

// Box<dyn AnyReader> as a plain Box<dyn Read> source.
pub(crate) struct PlainReader2(pub Box<dyn AnyReader>);

impl Read for PlainReader2 {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.0.read(buffer)
    }
}

#[cfg(test)]
#[path = "plain_reader2_tests.rs"]
mod plain_reader2_tests;
