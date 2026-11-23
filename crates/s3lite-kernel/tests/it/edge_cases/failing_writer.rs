
/// A writer that accepts `budget` writes and fails the next one.
pub(super) struct FailingWriter {
    pub(super) budget: usize,
}

impl std::io::Write for FailingWriter {
    fn write(&mut self, buffer: &[u8]) -> std::io::Result<usize> {
        if self.budget == 0 {
            return Err(std::io::Error::other("sink failed"));
        }
        self.budget -= 1;
        Ok(buffer.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
