use anyhow::Result;
use s3lite_rt::io;

// S2ReadCloser is the blocking `ReadCloser` view of an S2Compressed stream (what the object handlers hold on to).
pub(super) struct S2ReadCloser {
    pub(super) reader: std::sync::Mutex<s3lite_rt::io::PipeReader>,
    pub(super) pipe: s3lite_rt::io::PipeHandle,
}

impl io::ReadCloser for S2ReadCloser {
    fn read_into(&self, buffer: &mut [u8]) -> Result<usize> {
        use tokio::io::AsyncReadExt;
        let mut rd = self.reader.lock().unwrap();
        Ok(s3lite_rt::block_on(rd.read(buffer))?)
    }

    fn close(&self) -> Result<()> {
        self.pipe.close();
        Ok(())
    }
}
