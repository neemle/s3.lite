use std::sync::Arc;
use crate::internal::hash::reader::Reader;

/// Shared handle on a `hash.Reader` (the reference passes the `*hash.Reader` pointer around and reads
/// through it).
pub struct ArcReaderIo(pub Arc<Reader>);

impl std::io::Read for ArcReaderIo {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.0.read_shared(buffer)
    }
}

impl tokio::io::AsyncRead for ArcReaderIo {
    fn poll_read(self: std::pin::Pin<&mut Self>, _cx: &mut std::task::Context<'_>, buffer: &mut tokio::io::ReadBuf<'_>) -> std::task::Poll<std::io::Result<()>> {
        let this = self.get_mut();
        let n = match this.0.read_shared(buffer.initialize_unfilled()) {
            Ok(n) => n,
            Err(error) => return std::task::Poll::Ready(Err(error)),
        };
        buffer.advance(n);
        std::task::Poll::Ready(Ok(()))
    }
}

#[cfg(test)]
#[path = "arc_reader_io_tests.rs"]
mod arc_reader_io_tests;
