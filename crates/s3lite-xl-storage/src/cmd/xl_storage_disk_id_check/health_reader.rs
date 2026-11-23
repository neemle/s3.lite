use std::sync::Arc;
use crate::cmd::xl_storage_disk_id_check::HealthDiskCtxValue;

/// A reader that records a sign of life of the drive on every successful read.
pub(super) struct HealthReader<R> {
    pub(super) tracker: Arc<HealthDiskCtxValue>,
    pub(super) reader: R,
}

impl<R: std::io::Read> std::io::Read for HealthReader<R> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let count = self.reader.read(buffer)?;
        if count > 0 {
            self.tracker.log_success();
        }
        Ok(count)
    }
}
