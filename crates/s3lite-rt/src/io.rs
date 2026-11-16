//! Small `tokio::io` adapters for the sources that are plain blocking `std::io::Read`s.
use std::io;
use std::pin::Pin;
use std::task::{Context, Poll};
use tokio::io::{AsyncRead, AsyncReadExt, ReadBuf};

/// A blocking `std::io::Read` as an `AsyncRead`: the read runs inline in `poll_read` (never `Pending`). It is meant for
/// sources that are in memory, file backed or an already blocking pipe, which block the same way when read directly.
pub struct BlockingRead<R>(pub R);

impl<R: io::Read + Unpin> AsyncRead for BlockingRead<R> {
    fn poll_read(self: Pin<&mut Self>, _cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        let n = this.0.read(buf.initialize_unfilled())?;
        buf.advance(n);
        Poll::Ready(Ok(()))
    }
}

/// Everything `r` yields until its end.
pub async fn read_all<R: AsyncRead + Unpin + ?Sized>(r: &mut R) -> io::Result<Vec<u8>> {
    let mut out = Vec::new();
    r.read_to_end(&mut out).await?;
    Ok(out)
}

/// Fills `buf` unless the stream ends first: the number of bytes read, equal to `buf.len()` unless the end was reached
/// (`0` is a clean end before the first byte, a smaller count a stream that ended inside the buffer).
pub async fn read_full_or_end<R: AsyncRead + Unpin + ?Sized>(r: &mut R, buf: &mut [u8]) -> io::Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        match r.read(&mut buf[n..]).await? {
            0 => break,
            k => n += k,
        }
    }
    Ok(n)
}
