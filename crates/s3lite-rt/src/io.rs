//! Small `tokio::io` adapters for the sources that are plain blocking `std::io::Read`s.
use std::io;
use std::pin::Pin;
use std::task::{Context, Poll};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadBuf};

mod pipe;
mod readahead;
pub use pipe::{pipe, spawn_pipe, PipeFinisher, PipeHandle, PipeReader, PipeWriter};
pub use readahead::ReadAhead;

/// A synchronous reader that is closed explicitly and may be closed from another thread while a read is running (`&self`
/// on both methods): what an object stream owned by several holders needs. The native form is an `AsyncRead` that is
/// closed by dropping it; this trait is what is left of Go's `io.ReadCloser` until the holders are rewritten.
pub trait ReadCloser: Send + Sync {
    fn read_into(&self, buffer: &mut [u8]) -> anyhow::Result<usize>;
    fn close(&self) -> anyhow::Result<()>;
}

/// An explicit close (Go's `io.Closer`) for the readers and writers of the ioutil helpers; the native form is `Drop`.
pub trait IoCloser {
    fn close(&mut self) -> anyhow::Result<()>;
}

/// A blocking `std::io::Read` as an `AsyncRead`: the read runs inline in `poll_read` (never `Pending`). It is meant for
/// sources that are in memory, file backed or an already blocking pipe, which block the same way when read directly.
pub struct BlockingRead<R>(pub R);

impl<R: io::Read + Unpin> AsyncRead for BlockingRead<R> {
    fn poll_read(self: Pin<&mut Self>, _cx: &mut Context<'_>, buffer: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        let n = this.0.read(buffer.initialize_unfilled())?;
        buffer.advance(n);
        Poll::Ready(Ok(()))
    }
}

/// Everything `r` yields until its end.
pub async fn read_all<R: AsyncRead + Unpin + ?Sized>(reader: &mut R) -> io::Result<Vec<u8>> {
    let mut out = Vec::new();
    reader.read_to_end(&mut out).await?;
    Ok(out)
}

/// Fills `buf` unless the stream ends first: the number of bytes read, equal to `buf.len()` unless the end was reached
/// (`0` is a clean end before the first byte, a smaller count a stream that ended inside the buffer).
pub async fn read_full_or_end<R: AsyncRead + Unpin + ?Sized>(reader: &mut R, buffer: &mut [u8]) -> io::Result<usize> {
    let mut n = 0;
    while n < buffer.len() {
        match reader.read(&mut buffer[n..]).await? {
            0 => break,
            k => n += k,
        }
    }
    Ok(n)
}

/// A blocking `std::io::Write` as an `AsyncWrite`: the write runs inline in `poll_write` (never `Pending`), the mirror
/// of `BlockingRead`. It is meant for sinks that are in memory, file backed or an already blocking pipe.
pub struct BlockingWrite<W>(pub W);

impl<W: io::Write + Unpin> AsyncWrite for BlockingWrite<W> {
    fn poll_write(self: Pin<&mut Self>, _cx: &mut Context<'_>, buffer: &[u8]) -> Poll<io::Result<usize>> {
        Poll::Ready(self.get_mut().0.write(buffer))
    }

    fn poll_flush(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(self.get_mut().0.flush())
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.poll_flush(cx)
    }
}

/// Copies up to `n` bytes from `src` to `dst`: the number copied and whether all `n` arrived (`Ok(false)`: the source
/// ended first). Unlike `tokio::io::copy` the count survives a failing read or write.
pub async fn copy_n<R, W>(destination: &mut W, source: &mut R, n: u64) -> (u64, io::Result<bool>)
where
    R: AsyncRead + Unpin + ?Sized,
    W: AsyncWrite + Unpin + ?Sized,
{
    let mut buffer = vec![0u8; 32 * 1024];
    let mut copied = 0u64;
    while copied < n {
        let want = buffer.len().min((n - copied) as usize);
        let got = match source.read(&mut buffer[..want]).await {
            Ok(0) => return (copied, Ok(false)),
            Ok(got) => got,
            Err(error) => return (copied, Err(error)),
        };
        if let Err(error) = destination.write_all(&buffer[..got]).await {
            return (copied, Err(error));
        }
        copied += got as u64;
    }
    (copied, Ok(true))
}

/// An `AsyncRead` as a blocking `std::io::Read` (each read drives the future with `crate::block_on`): for sync consumers
/// that run on a blocking-pool or plain thread, such as the metacache stream reader.
pub struct BlockOnRead<R>(pub R);

impl<R: AsyncRead + Unpin> io::Read for BlockOnRead<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        crate::block_on(self.0.read(buffer))
    }
}
