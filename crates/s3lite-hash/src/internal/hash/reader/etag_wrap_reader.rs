use std::io::Read;
use crate::internal::etag;
use crate::internal::hash::reader::AnyReader;
use crate::internal::hash::reader::read_reader::read_blocking;

// etag.Wrap(..) result as a hash.AnyReader (always a Tagger).
pub(crate) struct EtagWrapReader(pub etag::WrapReader);

impl Read for EtagWrapReader {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        read_blocking(&mut self.0, buffer)
    }
}

impl AnyReader for EtagWrapReader {
    fn tagger_e_tag(&self) -> Option<etag::ETag> {
        Some(etag::Tagger::e_tag(&self.0))
    }
}

#[cfg(test)]
#[path = "etag_wrap_reader_tests.rs"]
mod etag_wrap_reader_tests;
