use std::pin::Pin;
use std::task::{Context, Poll};

pub(super) struct FailingSource;

impl tokio::io::AsyncRead for FailingSource {
    fn poll_read(self: Pin<&mut Self>, _cx: &mut Context<'_>, _buffer: &mut tokio::io::ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        Poll::Ready(Err(std::io::Error::other("source is gone")))
    }
}
