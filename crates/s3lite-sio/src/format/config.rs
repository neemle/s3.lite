use crate::prelude::Result;
use aes_gcm::aead::{Aead, KeyInit, Payload};
use crate::format::constants::{ERR_INVALID_KEY_SIZE, ERR_UNSUPPORTED_VERSION, VERSION10, VERSION20};
use crate::format::sio_error::SioError;
use crate::format::io_size::default_ciphers;
use crate::format::cipher::Cipher;
use crate::format::settings::Settings;
use crate::format::sioutil::sioutil;

// ---------------------------------------------------------------------------------------------
// Config

/// A Config describes a DARE encryption/decryption configuration.
#[derive(Debug, Clone, Default)]
pub struct Config {
    /// The minimal supported version of the format. If 0, Version10 is used.
    pub min_version: u8,
    /// The highest supported version of the format. If 0, Version20 is used.
    pub max_version: u8,
    /// A list of supported cipher suites. If empty, all (AES_GCM, CHACHA20_POLY1305) are supported;
    /// encryption uses the first entry (or the hardware preferred one).
    pub cipher_suites: Vec<u8>,
    /// The secret encryption key. It must be 32 bytes long.
    pub key: Vec<u8>,
    /// The first expected sequence number (decryption) / first sequence number (encryption).
    pub sequence_number: u32,
    /// Optional 12 byte nonce; bytes 4..12 become the per-stream random part of every package.
    /// If None, 8 random bytes are generated.
    pub nonce: Option<[u8; 12]>,
}

impl Config {
pub(crate) fn settings(&self) -> std::result::Result<Settings, SioError> {
        let key = <[u8; 32]>::try_from(self.key.as_slice()).map_err(|_| ERR_INVALID_KEY_SIZE)?;
        let min_version = if self.min_version == 0 { VERSION10 } else { self.min_version };
        let max_version = if self.max_version == 0 { VERSION20 } else { self.max_version };
        let is_version = |version: u8| version == VERSION10 || version == VERSION20;
        if !(is_version(min_version) && is_version(max_version) && min_version <= max_version) {
            return Err(ERR_UNSUPPORTED_VERSION);
        }
        let ciphers = if self.cipher_suites.is_empty() {
            default_ciphers(sioutil::native_aes())
        } else {
            self.cipher_suites.iter().map(|id| Cipher::from_id(*id)).collect::<std::result::Result<Vec<Cipher>, SioError>>()?
        };
        Ok(Settings { key, min_version, max_version, ciphers })
    }
}
