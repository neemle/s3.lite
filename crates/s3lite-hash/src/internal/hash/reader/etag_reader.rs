use std::io::Read;
use crate::internal::etag;
use crate::internal::hash::reader::AnyReader;
use crate::internal::hash::reader::read_reader::read_blocking;

// etag.NewReader(..) result as a hash.AnyReader (always a Tagger).
pub struct EtagReader(pub etag::Reader);

impl Read for EtagReader {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        read_blocking(&mut self.0, buffer)
    }
}

impl AnyReader for EtagReader {
    fn is_tagger(&self) -> bool {
        true
    }
    fn tagger_e_tag(&self) -> Option<etag::ETag> {
        Some(etag::Tagger::e_tag(&self.0))
    }
}

#[cfg(test)]
#[path = "etag_reader_tests.rs"]
mod etag_reader_tests;
