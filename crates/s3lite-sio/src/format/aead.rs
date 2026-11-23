use crate::prelude::Result;
use aes_gcm::aead::{Aead, KeyInit, Payload};
use crate::format::constants::NOT_AUTHENTIC;
use crate::format::sio_error::SioError;
use crate::format::cipher::Cipher;

// ---------------------------------------------------------------------------------------------
// AEAD wrapper

pub(in super::super) enum AEAD {
    Aes(aes_gcm::Aes256Gcm),
    ChaCha(chacha20poly1305::ChaCha20Poly1305),
}

impl AEAD {
pub(crate) fn new(cipher: Cipher, key: &[u8; 32]) -> AEAD {
        match cipher {
            Cipher::AesGcm => AEAD::Aes(aes_gcm::Aes256Gcm::new(key.into())),
            Cipher::ChaCha20Poly1305 => AEAD::ChaCha(chacha20poly1305::ChaCha20Poly1305::new(key.into())),
        }
    }

pub(crate) fn seal(&self, nonce: &[u8; 12], aad: &[u8], plaintext: &[u8]) -> Vec<u8> {
        let payload = Payload { msg: plaintext, aad };
        match self {
            AEAD::Aes(cipher) => cipher.encrypt(nonce.into(), payload).expect("aead seal"),
            AEAD::ChaCha(cipher) => cipher.encrypt(nonce.into(), payload).expect("aead seal"),
        }
    }

pub(crate) fn open(&self, nonce: &[u8; 12], aad: &[u8], ciphertext: &[u8]) -> std::result::Result<Vec<u8>, SioError> {
        let payload = Payload { msg: ciphertext, aad };
        match self {
            AEAD::Aes(cipher) => cipher.decrypt(nonce.into(), payload).map_err(|_| NOT_AUTHENTIC),
            AEAD::ChaCha(cipher) => cipher.decrypt(nonce.into(), payload).map_err(|_| NOT_AUTHENTIC),
        }
    }
}
