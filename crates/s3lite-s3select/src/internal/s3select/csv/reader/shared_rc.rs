use parking_lot::Mutex as PMutex;
use std::io::Read;
use std::sync::Arc;
use crate::internal::ioutil::IoReadCloser;

/// Shared handle to the raw input: used by the splitter (through buf) and by Close.
pub(super) struct SharedRC(pub(super) Arc<PMutex<Box<dyn IoReadCloser + Send>>>);

impl Read for SharedRC {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.0.lock().read(buffer)
    }
}
