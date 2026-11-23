use crate::prelude::*;

/// `std::io::Write` into a buffer that a task drains between two writes.
#[derive(Clone, Default)]
pub(crate) struct MrfBuffer(pub(super) Arc<std::sync::Mutex<Vec<u8>>>);

impl std::io::Write for MrfBuffer {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl MrfBuffer {
pub(crate) fn take(&self) -> Vec<u8> {
        std::mem::take(&mut *self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner))
    }
}
