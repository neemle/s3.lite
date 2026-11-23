use crate::internal::ioutil::IoReadCloser;
use std::io::Read;

/// io.LimitedReader
pub(crate) struct LimitedReader {
    pub reader: Box<dyn IoReadCloser + Send>,
    pub n: i64,
}

impl Read for LimitedReader {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        if self.n <= 0 {
            return Ok(0);
        }
        let mut window = buffer;
        if window.len() as i64 > self.n {
            window = &mut window[..self.n as usize];
        }
        let n = self.reader.read(window)?;
        self.n -= n as i64;
        Ok(n)
    }
}
