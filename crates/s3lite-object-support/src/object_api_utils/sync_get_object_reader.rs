use s3lite_kernel::internal::ioutil as xioutil;
use s3lite_service_core::cmd::sync_read_from;
use anyhow::Result;
use s3lite_types::reloc::readers::GetObjectReader;

// SyncGetObjectReader adapts a GetObjectReader to a blocking Read + Close (std::io::Read + IoCloser),
// for sync consumers such as the S3 Select object reader.
pub struct SyncGetObjectReader(pub GetObjectReader);

impl std::io::Read for SyncGetObjectReader {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        sync_read_from(&mut self.0, buffer)
    }
}

impl xioutil::IoCloser for SyncGetObjectReader {
    fn close(&mut self) -> Result<()> {
        self.0.close()
    }
}
