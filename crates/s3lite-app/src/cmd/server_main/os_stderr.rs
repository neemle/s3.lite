use s3lite_api::prelude::*;
use std::io::Write as _;
use crate::cmd::server_main::IoWriteCloser;

// os.Stderr as an io.WriteCloser
pub(crate) struct OsStderr;

impl IoWriteCloser for OsStderr {
    fn write_from(&self, buffer: &[u8]) -> std::io::Result<usize> {
        std::io::stderr().write(buffer)
    }
    fn close(&self) -> Result<()> {
        Ok(())
    }
}
