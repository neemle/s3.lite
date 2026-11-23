//! PORT OF go-src/internal/kms/secret-key.go (312 lines)

#![warn(unused_must_use)]

mod secret_key_type;
mod parse_decrypt;
mod secret_key;
mod constants;
mod sealed_parts;
mod ciphertext;
mod b64vec;
mod ciphertext_json;

pub(crate) use secret_key_type::SecretKeyType;
pub use parse_decrypt::{new_builtin, parse_secret_key};
pub(crate) use parse_decrypt::parse_ciphertext;
pub(crate) use secret_key::SecretKey;
pub(crate) use ciphertext::Ciphertext;

use parse_decrypt::{decrypt_aes256_gcm, decrypt_cha_cha20_poly1305, random_bytes, split_trailer};
use constants::{AES256GCM, CHACHA20POLY1305, IV_SIZE, NONCE_SIZE, RAND_SIZE};
use sealed_parts::{SealedParts};
use ciphertext_json::{CiphertextJSON};
