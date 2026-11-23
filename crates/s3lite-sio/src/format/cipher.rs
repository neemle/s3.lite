use crate::prelude::Result;
use aes_gcm::aead::{Aead, KeyInit, Payload};
use crate::format::constants::{AES_GCM, CHACHA20_POLY1305, ERR_UNSUPPORTED_CIPHER};
use crate::format::sio_error::SioError;

/// A DARE cipher suite; the id is the byte of the package header.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in super::super) enum Cipher {
    AesGcm,
    ChaCha20Poly1305,
}

impl Cipher {
pub(crate) fn from_id(id: u8) -> std::result::Result<Cipher, SioError> {
        match id {
            AES_GCM => Ok(Cipher::AesGcm),
            CHACHA20_POLY1305 => Ok(Cipher::ChaCha20Poly1305),
            _ => Err(ERR_UNSUPPORTED_CIPHER),
        }
    }

pub(crate) fn id(self) -> u8 {
        match self {
            Cipher::AesGcm => AES_GCM,
            Cipher::ChaCha20Poly1305 => CHACHA20_POLY1305,
        }
    }

/// The slot of the cipher in a table of two.
    pub(crate) fn index(self) -> usize {
        usize::from(self.id())
    }
}
