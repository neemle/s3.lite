use std::sync::Arc;
use crate::internal::hash::reader::Reader;
use crate::internal::hash::reader::ArcReaderIo;

/// Method forwards on the nilable `*hash.Reader` (`Option<Arc<Reader>>`), as the reference calls them through
/// the pointer.
pub trait ReaderPtr {
    fn size(&self) -> i64;
    fn actual_size(&self) -> i64;
    /// A second handle on the same shared reader, usable as `io::Reader` / `tokio::io::AsyncRead`.
    fn clone_reader(&self) -> ArcReaderIo;
}

impl ReaderPtr for Option<Arc<Reader>> {
    fn size(&self) -> i64 {
        self.as_ref().expect("nil hash.Reader").size()
    }
    fn actual_size(&self) -> i64 {
        self.as_ref().expect("nil hash.Reader").actual_size()
    }
    fn clone_reader(&self) -> ArcReaderIo {
        ArcReaderIo(self.as_ref().expect("nil hash.Reader").clone())
    }
}

#[cfg(test)]
#[path = "reader_ptr_tests.rs"]
mod reader_ptr_tests;
