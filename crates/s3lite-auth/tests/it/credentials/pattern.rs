use s3lite_auth::auth::*;
use s3lite_time::Timestamp;
use serde_json::{Value, json};
use std::io::Read;

/// A reader that serves a fixed byte pattern and then fails.
pub(super) struct Pattern(pub(super) Vec<u8>);

impl Read for Pattern {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        if self.0.len() < buffer.len() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "pattern exhausted",
            ));
        }
        buffer.copy_from_slice(&self.0[..buffer.len()]);
        self.0.drain(..buffer.len());
        Ok(buffer.len())
    }
}
