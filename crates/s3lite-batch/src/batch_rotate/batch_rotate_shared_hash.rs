use std::sync::Arc;
use crate::internal::hash;

// batchRotateSharedHash reads through a shared *hash.Reader, as the reference aliases the pointer.
pub(crate) struct BatchRotateSharedHash(pub Arc<hash::Reader>);

impl std::io::Read for BatchRotateSharedHash {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        // hash::Reader serializes reads on its own mutex (the reference aliases the *hash.Reader
        // pointer).
        self.0.read_shared(buffer)
    }
}
