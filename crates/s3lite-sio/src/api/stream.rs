use std::sync::Arc;
use std::io::Read;
use crate::format::AEAD;
use crate::api::StreamReader;

/// Stream provides STREAM-style authenticated encryption of byte streams.
pub struct Stream {
    pub(super) aead: Arc<AEAD>,
}

impl Stream {
/// NonceSize returns the size of the nonce in bytes.
    pub fn nonce_size(&self) -> usize {
        8
    }

/// EncryptReader returns an io.Reader that encrypts everything read from src.
    pub fn encrypt_reader<R: Read>(&self, source: R, nonce: &[u8], associated_data: Option<&[u8]>) -> StreamReader<R> {
        StreamReader::new(source, self, nonce, associated_data, true)
    }

/// DecryptReader returns an io.Reader that decrypts everything read from src.
    pub fn decrypt_reader<R: Read>(&self, source: R, nonce: &[u8], associated_data: Option<&[u8]>) -> StreamReader<R> {
        StreamReader::new(source, self, nonce, associated_data, false)
    }
}
