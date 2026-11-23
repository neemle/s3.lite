use std::task::Context as TaskContext;
use std::io::Read;
use std::pin::Pin;
use std::task::Poll;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use crate::format::{
    AEAD, Cipher, Config, DecCore, ERR_PACKAGE_OUT_OF_ORDER, ERR_PAYLOAD_TOO_SHORT,
    ERR_UNEXPECTED_DATA, ERR_UNEXPECTED_EOF, ERR_UNSUPPORTED_CIPHER, ERR_UNSUPPORTED_VERSION,
    EncCore, FINAL_FLAG, HEADER_SIZE, MAX_PAYLOAD_SIZE, SioError, TAG_SIZE, VERSION10, VERSION20,
    io_err,
};
use crate::adapters::core::Core;

// ---------------------------------------------------------------------------------------------
// Writer adapter (EncryptWriter / DecryptWriter)

/// DareWriter transforms everything written to it and forwards the result to `dst`.
/// Call `shutdown().await` to finish the stream: decryption verifies completeness there.
pub struct DareWriter<W> {
    pub(super) dst: W,
    pub(super) core: Core,
    pub(super) closed: bool,
}

impl<W> DareWriter<W> {
pub(crate) fn new(destination: W, core: Core) -> DareWriter<W> {
        DareWriter { dst: destination, core, closed: false }
    }
}

impl<W: AsyncWrite + Unpin> DareWriter<W> {
pub(super) fn poll_drain(&mut self, context: &mut TaskContext<'_>) -> Poll<std::io::Result<()>> {
        while !self.core.drained() {
            let result = {
                let avail = self.core.available();
                Pin::new(&mut self.dst).poll_write(context, avail)
            };
            match result {
                Poll::Pending => return Poll::Pending,
                Poll::Ready(Err(error)) => return Poll::Ready(Err(error)),
                Poll::Ready(Ok(0)) => return Poll::Ready(Err(std::io::Error::new(std::io::ErrorKind::WriteZero, "failed to write"))),
                Poll::Ready(Ok(n)) => self.core.consume(n),
            }
        }
        Poll::Ready(Ok(()))
    }
}

impl<W: AsyncWrite + Unpin> AsyncWrite for DareWriter<W> {
    fn poll_write(self: Pin<&mut Self>, context: &mut TaskContext<'_>, buffer: &[u8]) -> Poll<std::io::Result<usize>> {
        let this = self.get_mut();
        if this.closed {
            return Poll::Ready(Err(std::io::Error::other("sio: write on closed writer")));
        }
        match this.poll_drain(context) {
            Poll::Pending => return Poll::Pending,
            Poll::Ready(Err(error)) => return Poll::Ready(Err(error)),
            Poll::Ready(Ok(())) => {}
        }
        if let Err(error) = this.core.feed(buffer) {
            return Poll::Ready(Err(io_err(error)));
        }
        Poll::Ready(Ok(buffer.len()))
    }

    fn poll_flush(self: Pin<&mut Self>, context: &mut TaskContext<'_>) -> Poll<std::io::Result<()>> {
        let this = self.get_mut();
        match this.poll_drain(context) {
            Poll::Ready(Ok(())) => Pin::new(&mut this.dst).poll_flush(context),
            other => other,
        }
    }

    fn poll_shutdown(self: Pin<&mut Self>, context: &mut TaskContext<'_>) -> Poll<std::io::Result<()>> {
        let this = self.get_mut();
        if !this.closed {
            this.closed = true;
            if let Err(error) = this.core.finish() {
                return Poll::Ready(Err(io_err(error)));
            }
        }
        match this.poll_drain(context) {
            Poll::Ready(Ok(())) => Pin::new(&mut this.dst).poll_shutdown(context),
            other => other,
        }
    }
}
