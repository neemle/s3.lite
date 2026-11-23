use crate::prelude::Result;
use aes_gcm::aead::{Aead, KeyInit, Payload};
use crate::format::cipher::Cipher;

/// The checked and defaulted parts of a [`Config`]: what the transform cores are built from.
pub(in super::super) struct Settings {
    pub(crate) key: [u8; 32],
    pub(crate) min_version: u8,
    pub(crate) max_version: u8,
    /// The accepted ciphers; encryption uses the first one. Never empty.
    pub(crate) ciphers: Vec<Cipher>,
}
