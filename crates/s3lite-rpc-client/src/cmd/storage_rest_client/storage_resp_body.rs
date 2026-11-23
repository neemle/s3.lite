use crate::internal::http as xhttp;
use crate::internal::ioutil as xioutil;
use tokio::io::AsyncRead;

// Response body returned by the rest client (io.ReadCloser). The rest client hands out a blocking
// io.ReadCloser; this wrapper exposes it as a tokio AsyncRead and keeps the Closer for DrainBody.
pub(crate) struct StorageRespBody(pub Box<dyn xioutil::IoReadCloser + Send>);

impl StorageRespBody {
// xhttp.DrainBody(respBody)
    pub(crate) fn drain(self) {
        xhttp::drain_body(Some(self.0));
    }
}

impl AsyncRead for StorageRespBody {
    fn poll_read(mut self: std::pin::Pin<&mut Self>, _cx: &mut std::task::Context<'_>, buffer: &mut tokio::io::ReadBuf<'_>) -> std::task::Poll<std::io::Result<()>> {
        // TODO(compile): blocking read inside poll_read (rest client bodies are sync io::Read)
        let n = match std::io::Read::read(&mut self.0, buffer.initialize_unfilled()) {
            Ok(n) => n,
            Err(error) => return std::task::Poll::Ready(Err(error)),
        };
        buffer.advance(n);
        std::task::Poll::Ready(Ok(()))
    }
}
