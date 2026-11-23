use crate::prelude::Result;
use aes_gcm::aead::{Aead, KeyInit, Payload};
use crate::format::constants::{ERR_CIPHERTEXT_TOO_LARGE, ERR_PAYLOAD_TOO_SHORT, ERR_PLAINTEXT_TOO_LARGE, ERR_UNEXPECTED_EOF, HEADER_SIZE, MAX_DECRYPTED_SIZE, MAX_ENCRYPTED_SIZE, MAX_PACKAGE_SIZE, MAX_PAYLOAD_SIZE, TAG_SIZE};
use crate::format::sio_error::SioError;
use crate::format::cipher::Cipher;

pub(in super::super) fn io_err(error: SioError) -> std::io::Error {
    let kind = if error == ERR_UNEXPECTED_EOF { std::io::ErrorKind::UnexpectedEof } else { std::io::ErrorKind::InvalidData };
    std::io::Error::new(kind, error)
}

/// The ciphers used when `Config::cipher_suites` is empty: the hardware accelerated one first.
pub(in super::super) fn default_ciphers(native_aes: bool) -> Vec<Cipher> {
    if native_aes {
        vec![Cipher::AesGcm, Cipher::ChaCha20Poly1305]
    } else {
        vec![Cipher::ChaCha20Poly1305, Cipher::AesGcm]
    }
}

// ---------------------------------------------------------------------------------------------
// Sizes

/// EncryptedSize computes the size of an encrypted data stream from the plaintext size.
pub fn encrypted_size(size: u64) -> Result<u64> {
    if size > MAX_DECRYPTED_SIZE {
        return Err(anyhow::Error::new(ERR_PLAINTEXT_TOO_LARGE));
    }
    let mut enc_size = (size / MAX_PAYLOAD_SIZE as u64) * MAX_PACKAGE_SIZE as u64;
    let remainder = size % MAX_PAYLOAD_SIZE as u64;
    if remainder > 0 {
        enc_size += remainder + (HEADER_SIZE + TAG_SIZE) as u64;
    }
    Ok(enc_size)
}

/// DecryptedSize computes the size of a decrypted data stream from the ciphertext size.
pub fn decrypted_size(size: u64) -> Result<u64> {
    if size > MAX_ENCRYPTED_SIZE {
        return Err(anyhow::Error::new(ERR_CIPHERTEXT_TOO_LARGE));
    }
    let mut dec_size = (size / MAX_PACKAGE_SIZE as u64) * MAX_PAYLOAD_SIZE as u64;
    let remainder = size % MAX_PACKAGE_SIZE as u64;
    if remainder > 0 {
        if remainder <= (HEADER_SIZE + TAG_SIZE) as u64 {
            return Err(anyhow::Error::new(ERR_PAYLOAD_TOO_SHORT));
        }
        dec_size += remainder - (HEADER_SIZE + TAG_SIZE) as u64;
    }
    Ok(dec_size)
}
