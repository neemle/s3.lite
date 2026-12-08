use std::sync::Arc;
use std::io::Read;

// helper for the reference pattern of wrapping one io.Reader repeatedly (io.LimitReader(d.reader,
// n))
pub struct SharedReader(pub Arc<parking_lot::Mutex<Box<dyn Read + Send>>>);

impl Read for SharedReader {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.0.lock().read(buffer)
    }
}
