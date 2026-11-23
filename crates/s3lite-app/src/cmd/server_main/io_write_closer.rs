use s3lite_api::prelude::*;
use s3lite_api::internal::logger;

// Go: io.WriteCloser
pub trait IoWriteCloser: Send + Sync {
    fn write_from(&self, buffer: &[u8]) -> std::io::Result<usize>;
    fn close(&self) -> Result<()>;
}

impl IoWriteCloser for logger::Writer {
    fn write_from(&self, buffer: &[u8]) -> std::io::Result<usize> {
        logger::Writer::write_from(self, buffer)
    }
    fn close(&self) -> Result<()> {
        logger::Writer::close(self)
    }
}
