use s3lite_api::prelude::*;
use crate::cmd::server_main::IoWriteCloser;

// adapter: io_WriteCloser -> std::io::Write
pub(crate) struct WriteCloserWriter(pub Arc<dyn IoWriteCloser>);

impl std::io::Write for WriteCloserWriter {
    fn write(&mut self, buffer: &[u8]) -> std::io::Result<usize> {
        self.0.write_from(buffer)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
