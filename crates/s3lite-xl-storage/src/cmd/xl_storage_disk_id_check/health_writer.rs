use std::sync::Arc;
use crate::cmd::xl_storage_disk_id_check::HealthDiskCtxValue;

/// A writer that records a sign of life of the drive on every complete write.
pub(super) struct HealthWriter<W> {
    pub(super) tracker: Arc<HealthDiskCtxValue>,
    pub(super) writer: W,
}

impl<W: std::io::Write> std::io::Write for HealthWriter<W> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        let count = self.writer.write(bytes)?;
        if count == bytes.len() {
            self.tracker.log_success();
        }
        Ok(count)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.writer.flush()
    }
}
