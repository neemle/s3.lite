use std::io::Read;
use crate::internal::etag;
use crate::internal::hash::reader::Reader;

// ---------------------------------------------------------------------------
// Rust-side stand-ins for the reference interface type assertions (`src.(*Reader)`,
// `src.(etag.Tagger)`). TODO(port): etag::{NewReader, Wrap} are assumed to accept Box<dyn Read +
// Send> and to return something that implements AnyReader.
// ---------------------------------------------------------------------------
pub trait AnyReader: Read + Send {
    // _, ok := src.(etag.Tagger)
    fn is_tagger(&self) -> bool {
        false
    }
    // t.ETag() when src is an etag.Tagger
    fn tagger_e_tag(&self) -> Option<etag::ETag> {
        None
    }
    // r, ok := src.(*Reader): Some(reader) (moved out, leaving an empty shell behind) when src is a *Reader.
    fn take_hash_reader(&mut self) -> Option<Reader> {
        None
    }
}

#[cfg(test)]
#[path = "any_reader_tests.rs"]
mod any_reader_tests;
