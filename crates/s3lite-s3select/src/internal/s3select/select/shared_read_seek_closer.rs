use parking_lot::Mutex as PMutex;
use crate::prelude::Result;
use std::sync::Arc;
use crate::internal::ioutil::IoCloser;
use std::io::Read;
use crate::internal::s3select::select::ReadSeekCloser;

/// shared handle to the ReadSeekCloser (the Go code aliases it in several readers)
pub(crate) struct SharedReadSeekCloser(pub Arc<PMutex<Box<dyn ReadSeekCloser>>>);

impl Read for SharedReadSeekCloser {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.0.lock().read(buffer)
    }
}

impl IoCloser for SharedReadSeekCloser {
    fn close(&mut self) -> Result<()> {
        self.0.lock().close()
    }
}
