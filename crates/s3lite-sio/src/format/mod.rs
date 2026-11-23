mod constants;
mod sio_error;
mod io_size;
mod config;
mod cipher;
mod settings;
pub mod sioutil;
mod aead;
mod enc_core;
mod dec_core;

pub use constants::{
    AES_GCM, CHACHA20_POLY1305, ERR_CIPHERTEXT_TOO_LARGE, ERR_INVALID_KEY_SIZE, ERR_NOT_AUTHENTIC,
    ERR_PACKAGE_OUT_OF_ORDER, ERR_PAYLOAD_TOO_SHORT, ERR_PLAINTEXT_TOO_LARGE, ERR_UNEXPECTED_DATA,
    ERR_UNEXPECTED_EOF, ERR_UNSUPPORTED_CIPHER, ERR_UNSUPPORTED_VERSION, NOT_AUTHENTIC, VERSION10,
    VERSION20,
};
pub(super) use constants::{
    FINAL_FLAG, HEADER_SIZE, MAX_DECRYPTED_SIZE, MAX_ENCRYPTED_SIZE, MAX_PACKAGE_SIZE,
    MAX_PAYLOAD_SIZE, TAG_SIZE,
};
pub use sio_error::SioError;
pub(super) use io_size::{default_ciphers, io_err};
pub use io_size::{decrypted_size, encrypted_size};
pub use config::Config;
pub(super) use cipher::Cipher;
pub(super) use settings::Settings;
pub(super) use aead::AEAD;
pub(super) use enc_core::EncCore;
pub(super) use dec_core::DecCore;
