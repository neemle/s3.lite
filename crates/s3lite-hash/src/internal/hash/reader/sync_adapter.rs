use std::io::Read;
use crate::internal::hash::reader::read_reader::read_blocking;

// AsyncRead -> io.Reader
pub struct SyncAdapter<T: tokio::io::AsyncRead + Send + Unpin>(pub T);

impl<T: tokio::io::AsyncRead + Send + Unpin> Read for SyncAdapter<T> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        read_blocking(&mut self.0, buffer)
    }
}

#[cfg(test)]
#[path = "sync_adapter_tests.rs"]
mod sync_adapter_tests;
