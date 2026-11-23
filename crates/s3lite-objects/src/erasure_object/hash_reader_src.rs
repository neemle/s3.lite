use crate::prelude::Arc;

// The sync `Read` view of a hash reader that is shared between the request body, the raw reader and the checksum reader.
pub struct HashReaderSrc(pub Arc<crate::internal::hash::Reader>);

impl std::io::Read for HashReaderSrc {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        // hash::Reader serializes reads on its own mutex.
        self.0.read_shared(buffer)
    }
}
