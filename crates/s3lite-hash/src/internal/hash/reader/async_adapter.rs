use std::io::Read;

// io.Reader -> AsyncRead (the wrapped reader never blocks the executor longer than a plain Read does).
pub(crate) struct AsyncAdapter<R: Read + Send + Unpin>(pub R);

impl<R: Read + Send + Unpin> tokio::io::AsyncRead for AsyncAdapter<R> {
    fn poll_read(self: std::pin::Pin<&mut Self>, _cx: &mut std::task::Context<'_>, buffer: &mut tokio::io::ReadBuf<'_>) -> std::task::Poll<std::io::Result<()>> {
        let this = self.get_mut();
        match this.0.read(buffer.initialize_unfilled()) {
            Ok(n) => {
                buffer.advance(n);
                std::task::Poll::Ready(Ok(()))
            }
            Err(error) => std::task::Poll::Ready(Err(error)),
        }
    }
}

#[cfg(test)]
#[path = "async_adapter_tests.rs"]
mod async_adapter_tests;
