#![warn(unused_must_use)]
//! Reader of the legacy password protected payload format (salt | algorithm id | nonce | DARE stream, key derived
//! with argon2id or PBKDF2). The server only reads it: legacy at-rest IAM and config objects were written in this
//! format (`services::iam_object_store::decryptDataWith` tries it with the root credential before the KMS).
use hmac::KeyInit as _;
use anyhow::{anyhow, Error, Result};
use std::io::Read;

const PBKDF2_COST: u32 = 8192;
const SALT_SIZE: usize = 32;
const NONCE_SIZE: usize = 8;

/// The AEAD and key derivation a payload was written with, named by the byte behind its salt.
#[derive(Clone, Copy)]
enum PayloadCipher {
    /// 0x00: argon2id + AES-256-GCM
    Argon2AesGcm,
    /// 0x01: argon2id + ChaCha20-Poly1305
    Argon2ChaCha20Poly1305,
    /// 0x02: FIPS: pbkdf2 (HMAC-SHA256, 8192 rounds) + AES-256-GCM
    Pbkdf2AesGcm,
}

impl PayloadCipher {
    fn from_id(id: u8) -> Result<PayloadCipher> {
        match id {
            0x00 => Ok(PayloadCipher::Argon2AesGcm),
            0x01 => Ok(PayloadCipher::Argon2ChaCha20Poly1305),
            0x02 => Ok(PayloadCipher::Pbkdf2AesGcm),
            _ => Err(anyhow!("payload: invalid encryption algorithm ID")),
        }
    }

    fn derive_key(self, password: &[u8], salt: &[u8]) -> [u8; 32] {
        match self {
            PayloadCipher::Pbkdf2AesGcm => pbkdf2_id_key(password, salt),
            PayloadCipher::Argon2AesGcm | PayloadCipher::Argon2ChaCha20Poly1305 => argon2_id_key(password, salt),
        }
    }

    /// The DARE stream (AEAD) for this cipher: the single seam to the sio implementation.
    fn stream(self, key: &[u8; 32]) -> s3lite_sio::Stream {
        let algorithm = match self {
            PayloadCipher::Argon2AesGcm | PayloadCipher::Pbkdf2AesGcm => s3lite_sio::AES_256_GCM,
            PayloadCipher::Argon2ChaCha20Poly1305 => s3lite_sio::CHA_CHA20_POLY1305,
        };
        algorithm.stream(key).expect("the sio algorithms accept a 32 byte key")
    }
}

/// IsEncrypted reports whether data is encrypted (madmin-go encrypt.go): more than 32 bytes and a known
/// AEAD id right behind the 32 byte salt.
pub fn is_encrypted(data: &[u8]) -> bool {
    data.get(SALT_SIZE).is_some_and(|id| PayloadCipher::from_id(*id).is_ok())
}

/// pbkdf2.Key(password, salt, 8192, 32, sha256.New)
fn pbkdf2_id_key(password: &[u8], salt: &[u8]) -> [u8; 32] {
    use hmac::{Hmac, Mac};
    type HmacSha256 = Hmac<sha2::Sha256>;
    // one output block (32 bytes == hash size): U1 = PRF(P, S || INT(1)), Ui = PRF(P, Ui-1), T = U1 ^ ... ^ Uc
    let prf = HmacSha256::new_from_slice(password).expect("hmac accepts any key length");
    let mut block = {
        let mut mac = prf.clone();
        mac.update(salt);
        mac.update(&1u32.to_be_bytes());
        mac.finalize().into_bytes()
    };
    let mut xored = block;
    for _ in 1..PBKDF2_COST {
        let mut mac = prf.clone();
        mac.update(&block);
        block = mac.finalize().into_bytes();
        for (xor_target, block_byte) in xored.iter_mut().zip(block.iter()) {
            *xor_target ^= *block_byte;
        }
    }
    let mut out = [0u8; 32];
    out.copy_from_slice(&xored);
    out
}

/// Derives a 32 byte key from the password and salt: argon2.IDKey(password, salt, 1, 64*1024, 4, 32).
fn argon2_id_key(password: &[u8], salt: &[u8]) -> [u8; 32] {
    // argon2.IDKey(password, salt, time=1, memory=64*1024 KiB, threads=4, keyLen=32)
    let parameters = argon2::Params::new(64 * 1024, 1, 4, Some(32)).expect("the argon2 parameters are valid");
    let argon2 = argon2::Argon2::new(argon2::Algorithm::Argon2id, argon2::Version::V0x13, parameters);
    let mut key = [0u8; 32];
    // The salt is 32 bytes (argon2 wants at least 8) and the password is not limited.
    argon2.hash_password_into(password, salt, &mut key).expect("argon2 accepts a 32 byte salt");
    key
}

/// ErrMaliciousData indicates that the stream cannot be decrypted by provided credentials.
fn err_malicious_data() -> Error {
    anyhow!("sio: data is not authentic")
}

/// ErrUnexpectedHeader indicates that the data stream returned unexpected header
fn err_unexpected_header() -> Error {
    anyhow!("payload: data stream contains unexpected header")
}

/// DecryptData decrypts the data with the key derived from the salt (part of data) and the password.
pub fn decrypt_data(password: &str, mut data: impl Read) -> Result<Vec<u8>> {
    // Parse the stream label: salt | algorithm id | nonce
    let mut label = [0u8; SALT_SIZE + 1 + NONCE_SIZE];
    data.read_exact(&mut label).map_err(|_| err_unexpected_header())?;
    let (salt, rest) = label.split_at(SALT_SIZE);
    let (id, nonce) = (rest[0], &rest[1..]);
    let cipher = PayloadCipher::from_id(id)?;

    // Derive the encryption key and initialize a decryption reader
    let key = cipher.derive_key(password.as_bytes(), salt);
    let mut dec_reader = cipher.stream(&key).decrypt_reader(data, nonce, None);
    let mut out = Vec::new();
    dec_reader.read_to_end(&mut out).map_err(decrypt_error)?;
    Ok(out)
}

/// decryptError maps the failure of the decrypting reader: authenticity failures (`InvalidData`) are malicious data,
/// IO failures of the wrapped source pass through.
fn decrypt_error(error: std::io::Error) -> Error {
    if error.kind() == std::io::ErrorKind::InvalidData {
        err_malicious_data()
    } else {
        anyhow::Error::new(error)
    }
}

