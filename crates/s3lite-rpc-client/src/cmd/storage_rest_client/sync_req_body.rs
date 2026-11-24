use crate::internal::ioutil as xioutil;
use crate::prelude::Result;
use tokio::io::{AsyncRead, AsyncReadExt};

// Request body adapter: an AsyncRead as the blocking io.ReadCloser the rest client expects.
pub(crate) struct SyncReqBody(pub Box<dyn AsyncRead + Unpin + Send>);

impl std::io::Read for SyncReqBody {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        // TODO(compile): blocks on the runtime; requires a multi-thread tokio runtime.
        let inner = &mut self.0;
        s3lite_rt::block_on(inner.read(buffer))
    }
}

impl xioutil::IoCloser for SyncReqBody {
    fn close(&mut self) -> Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests;
