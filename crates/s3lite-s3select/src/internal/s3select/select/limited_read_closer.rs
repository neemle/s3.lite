use crate::prelude::Result;
use crate::internal::ioutil::IoCloser;
use std::io::Read;
use crate::internal::s3select::select::LimitedReader;

/// limitedReadCloser is like io.LimitedReader, but also implements io.Closer.
pub(crate) struct LimitedReadCloser {
    pub limited_reader: LimitedReader,
    // io.Closer is the same object as LimitedReader.R
}

impl Read for LimitedReadCloser {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.limited_reader.read(buffer)
    }
}

impl IoCloser for LimitedReadCloser {
    fn close(&mut self) -> Result<()> {
        self.limited_reader.reader.close()
    }
}
