use parking_lot::Mutex as PMutex;
use std::sync::Arc;
use std::io::Read;
use crate::internal::etag;
use crate::internal::hash::reader::AnyReader;

// A shared handle to a single src, as the reference happily aliases the same reader in two
// wrappers.
pub(crate) struct SharedAny(pub Arc<PMutex<Box<dyn AnyReader>>>);

impl Read for SharedAny {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.0.lock().read(buffer)
    }
}

impl etag::Tagger for SharedAny {
    fn e_tag(&self) -> etag::ETag {
        self.0.lock().tagger_e_tag().unwrap_or(etag::ETag(Vec::new()))
    }
}

#[cfg(test)]
#[path = "shared_any_tests.rs"]
mod shared_any_tests;
