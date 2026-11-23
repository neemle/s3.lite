use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::collections::VecDeque;
use std::io::{Read, Write};
use tokio::io::{AsyncRead, AsyncWrite};
use crate::adapters::{Core, DareReader, DareWriter};
use crate::format::{
    AEAD, Cipher, Config, DecCore, ERR_INVALID_KEY_SIZE, EncCore, NOT_AUTHENTIC, SioError,
    TAG_SIZE, io_err,
};
use crate::api::encrypt_decrypt::{decrypt_reader, encrypt_reader};
use crate::api::stream_reader::StreamReader;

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
