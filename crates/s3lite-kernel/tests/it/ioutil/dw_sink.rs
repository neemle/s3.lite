use s3lite_kernel::internal::ioutil::*;
use std::io::Write;
use std::time::Duration;
use crate::ioutil::rec::Rec;

pub(super) struct DwSink {
    pub(super) rec: Rec,
    pub(super) delay: Duration,
}

impl Write for DwSink {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        std::thread::sleep(self.delay);
        self.rec.write(bytes)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl IoWriter for DwSink {}

impl IoCloser for DwSink {
    fn close(&mut self) -> anyhow::Result<()> {
        self.rec.close()
    }
}
