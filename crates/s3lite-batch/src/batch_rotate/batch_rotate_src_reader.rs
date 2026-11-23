use crate::GetObjectReader;
use crate::internal::hash;

// 25 * time.Millisecond (ns)

// batchRotateSrcReader adapts an (async) GetObjectReader to the sync reader hash::NewReader
// reads from; the reader is closed when the adapter is dropped (Go: defer gr.Close()).
// TODO(port): bridge between AsyncRead and std::io::Read (sync).
pub(crate) struct BatchRotateSrcReader(pub GetObjectReader);

impl std::io::Read for BatchRotateSrcReader {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        s3lite_rt::block_on(tokio::io::AsyncReadExt::read(&mut self.0, buffer))
    }
}

impl hash::AnyReader for BatchRotateSrcReader {}

impl Drop for BatchRotateSrcReader {
    fn drop(&mut self) {
        let _ = self.0.close();
    }
}
