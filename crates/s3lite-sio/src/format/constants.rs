use crate::prelude::Result;
use aes_gcm::aead::{Aead, KeyInit, Payload};
use crate::format::sio_error::SioError;

// ---------------------------------------------------------------------------------------------
// Constants

/// Version20 specifies version 2.0
pub const VERSION20: u8 = 0x20;

/// Version10 specifies version 1.0
pub const VERSION10: u8 = 0x10;

/// AES_GCM specifies the cipher suite AES-GCM with 256 bit keys (Go: sio.AES_256_GCM, a byte).
pub const AES_GCM: u8 = 0x00;

/// CHACHA20_POLY1305 specifies the cipher suite ChaCha20Poly1305 with 256 bit keys.
pub const CHACHA20_POLY1305: u8 = 0x01;

pub(in super::super) const HEADER_SIZE: usize = 16;

pub(in super::super) const MAX_PAYLOAD_SIZE: usize = 1 << 16;

pub(in super::super) const TAG_SIZE: usize = 16;

pub(in super::super) const MAX_PACKAGE_SIZE: usize = MAX_PAYLOAD_SIZE + HEADER_SIZE + TAG_SIZE;

pub(in super::super) const MAX_DECRYPTED_SIZE: u64 = 1 << 48;

pub(in super::super) const MAX_ENCRYPTED_SIZE: u64 = MAX_DECRYPTED_SIZE + ((HEADER_SIZE + TAG_SIZE) as u64) * (MAX_DECRYPTED_SIZE / (MAX_PAYLOAD_SIZE as u64));

pub(in super::super) const FINAL_FLAG: u8 = 0x80;

/// NotAuthentic is returned when the ciphertext is not authentic (also the sio-go name).
pub const NOT_AUTHENTIC: SioError = SioError("sio: data is not authentic");

pub const ERR_NOT_AUTHENTIC: SioError = SioError("sio: data is not authentic");

pub const ERR_UNEXPECTED_EOF: SioError = SioError("sio: unexpected EOF");

pub const ERR_UNEXPECTED_DATA: SioError = SioError("sio: unexpected data after final package");

pub const ERR_INVALID_KEY_SIZE: SioError = SioError("sio: invalid key size");

pub const ERR_UNSUPPORTED_VERSION: SioError = SioError("sio: unsupported version");

pub const ERR_UNSUPPORTED_CIPHER: SioError = SioError("sio: unsupported cipher suite");

pub const ERR_PACKAGE_OUT_OF_ORDER: SioError = SioError("sio: sequence number mismatch");

pub const ERR_PAYLOAD_TOO_SHORT: SioError = SioError("sio: payload too short");

pub const ERR_PLAINTEXT_TOO_LARGE: SioError = SioError("sio: plaintext is too large");

pub const ERR_CIPHERTEXT_TOO_LARGE: SioError = SioError("sio: ciphertext is too large");
