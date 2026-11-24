use std::io::Read;
use std::time::Instant;

pub struct FirstByteRecorder {
    pub first_byte: Option<Instant>,
    pub source: Box<dyn Read + Send>,
}

impl Read for FirstByteRecorder {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        if self.first_byte.is_some() || buffer.is_empty() {
            return self.source.read(buffer);
        }
        // Read a single byte.
        let read = self.source.read(&mut buffer[..1]);
        if let Ok(count) = &read
            && *count > 0 {
                self.first_byte = Some(Instant::now());
            }
        read
    }
}

#[cfg(test)]
#[path = "first_byte_recorder_tests.rs"]
mod first_byte_recorder_tests;
