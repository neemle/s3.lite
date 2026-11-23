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
// Reader adapter (EncryptReader / DecryptReader)

/// DareReader transforms everything read from `src` (encrypting or decrypting depending on how it was built).
pub struct DareReader<R> {
    pub(super) src: R,
    pub(super) core: Core,
    pub(super) src_done: bool,
    pub(super) err: Option<SioError>,
    pub(super) buf: Vec<u8>,
}

impl<R> DareReader<R> {
pub(crate) fn new(source: R, core: Core) -> DareReader<R> {
        DareReader { src: source, core, src_done: false, err: None, buf: vec![0u8; 32 * 1024] }
    }

pub(super) fn copy_out(&mut self, destination: &mut [u8]) -> usize {
        let avail = self.core.available();
        let n = std::cmp::min(avail.len(), destination.len());
        destination[..n].copy_from_slice(&avail[..n]);
        self.core.consume(n);
        n
    }

/// Moves what the core has produced into `dst`.
    pub(super) fn copy_out_buf(&mut self, destination: &mut ReadBuf<'_>) {
        let avail = self.core.available();
        let n = std::cmp::min(avail.len(), destination.remaining());
        destination.put_slice(&avail[..n]);
        self.core.consume(n);
    }

/// Hands the `n` bytes now in `buf` to the core; `n == 0` means the source has ended.
    pub(super) fn absorb(&mut self, n: usize) {
        let res = if n == 0 {
            self.src_done = true;
            self.core.finish()
        } else {
            self.core.feed(&self.buf[..n])
        };
        if let Err(error) = res {
            self.err = Some(error);
        }
    }
}

impl<R: Read> Read for DareReader<R> {
    fn read(&mut self, destination: &mut [u8]) -> std::io::Result<usize> {
        if destination.is_empty() {
            return Ok(0);
        }
        loop {
            if !self.core.drained() {
                return Ok(self.copy_out(destination));
            }
            if let Some(error) = self.err {
                return Err(io_err(error));
            }
            if self.src_done {
                return Ok(0);
            }
            let n = self.src.read(&mut self.buf)?;
            self.absorb(n);
        }
    }
}

impl<R: AsyncRead + Unpin> AsyncRead for DareReader<R> {
    fn poll_read(self: Pin<&mut Self>, context: &mut TaskContext<'_>, destination: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        let this = self.get_mut();
        loop {
            if !this.core.drained() {
                this.copy_out_buf(destination);
                return Poll::Ready(Ok(()));
            }
            if let Some(error) = this.err {
                return Poll::Ready(Err(io_err(error)));
            }
            if this.src_done {
                return Poll::Ready(Ok(()));
            }
            let mut rb = ReadBuf::new(&mut this.buf);
            match Pin::new(&mut this.src).poll_read(context, &mut rb) {
                Poll::Pending => return Poll::Pending,
                Poll::Ready(Err(error)) => return Poll::Ready(Err(error)),
                Poll::Ready(Ok(())) => {
                    let n = rb.filled().len();
                    this.absorb(n);
                }
            }
        }
    }
}
