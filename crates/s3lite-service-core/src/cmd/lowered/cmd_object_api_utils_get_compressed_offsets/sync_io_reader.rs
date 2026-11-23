use crate::cmd::lowered::cmd_object_api_utils_get_compressed_offsets::object_reader::sync_read_from;

// SyncIoReader adapts an async io::Reader to a blocking std::io::Read (the DARE
// decrypt/skip readers are sync). Blocks the current thread while reading.
pub struct SyncIoReader(pub Box<dyn tokio::io::AsyncRead + Send + Unpin>);

impl std::io::Read for SyncIoReader {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        sync_read_from(&mut *self.0, buffer)
    }
}
