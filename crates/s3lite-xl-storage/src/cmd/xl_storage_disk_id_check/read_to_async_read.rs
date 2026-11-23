
// ReadToAsyncRead adapts a std::io::Read (xlStorage's ReadFileStream) to tokio's AsyncRead; reads block inline.
pub(crate) struct ReadToAsyncRead(pub Box<dyn std::io::Read + Send>);

impl tokio::io::AsyncRead for ReadToAsyncRead {
    fn poll_read(mut self: std::pin::Pin<&mut Self>, _cx: &mut std::task::Context<'_>, buffer: &mut tokio::io::ReadBuf<'_>) -> std::task::Poll<std::io::Result<()>> {
        let result = std::io::Read::read(&mut *self.0, buffer.initialize_unfilled()).map(|count| buffer.advance(count));
        std::task::Poll::Ready(result)
    }
}
