#![warn(unused_must_use)]
//! Reader of the legacy password protected payload format (salt | algorithm id | nonce | DARE stream, key derived
//! with argon2id or PBKDF2). The server only reads it: legacy at-rest IAM and config objects were written in this
//! format (`services::iam_object_store::decryptDataWith` tries it with the root credential before the KMS).
use hmac::KeyInit as _;
use anyhow::{anyhow, Error, Result};
use std::io::Read;

const AES_GCM: u8 = 0x00; // argon2idAESGCM
const C20P1305: u8 = 0x01; // argon2idChaCHa20Poly1305
const PBKDF2_AESGCM: u8 = 0x02; // FIPS: pbkdf2 (HMAC-SHA256, 8192 rounds) + AES-256-GCM
const PBKDF2_COST: u32 = 8192;


/// dareStream is the single seam to the sio DARE implementation: the stream (AEAD) for an algorithm ID.
fn dare_stream(id: u8, key: &[u8]) -> Result<s3lite_sio::Stream> {
    match id {
        AES_GCM | PBKDF2_AESGCM => s3lite_sio::AES_256_GCM.stream(key),
        C20P1305 => s3lite_sio::CHA_CHA20_POLY1305.stream(key),
        _ => Err(anyhow!("payload: invalid encryption algorithm ID")),
    }
}

/// IsEncrypted reports whether data is encrypted (madmin-go encrypt.go): more than 32 bytes and a known
/// AEAD id right behind the 32 byte salt.
pub fn is_encrypted(data: &[u8]) -> bool {
    if data.len() <= 32 {
        return false;
    }
    let byte = data[32];
    byte == PBKDF2_AESGCM || byte == AES_GCM || byte == C20P1305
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

/// argonErr reports a failure of the key derivation (invalid parameters, salt too short).
fn argon_err(error: argon2::Error) -> Error {
    anyhow!("payload: argon2: {error}")
}

/// Derives a 32 byte key from the password and salt: argon2.IDKey(password, salt, 1, 64*1024, 4, 32).
fn argon2_id_key(password: &[u8], salt: &[u8]) -> Result<[u8; 32]> {
    // argon2.IDKey(password, salt, time=1, memory=64*1024 KiB, threads=4, keyLen=32)
    let parameters = argon2::Params::new(64 * 1024, 1, 4, Some(32)).map_err(argon_err)?;
    let a2 = argon2::Argon2::new(argon2::Algorithm::Argon2id, argon2::Version::V0x13, parameters);
    let mut key = [0u8; 32];
    a2.hash_password_into(password, salt, &mut key).map_err(argon_err)?;
    Ok(key)
}

/// ErrMaliciousData indicates that the stream cannot be decrypted by provided credentials.
pub(crate) fn err_malicious_data() -> Error {
    anyhow!("sio: data is not authentic")
}

/// ErrUnexpectedHeader indicates that the data stream returned unexpected header
pub(crate) fn err_unexpected_header() -> Error {
    anyhow!("payload: data stream contains unexpected header")
}

fn parse_stream_label(reader: &mut impl Read) -> Result<([u8; 32], u8, Vec<u8>)> {
    let mut salt = [0u8; 32];
    let mut id = [0u8; 1];
    reader.read_exact(&mut salt).map_err(|_| err_unexpected_header())?;
    reader.read_exact(&mut id).map_err(|_| err_unexpected_header())?;
    let mut nonce = vec![0u8; 8];
    reader.read_exact(&mut nonce).map_err(|_| err_unexpected_header())?;
    Ok((salt, id[0], nonce))
}

/// DecryptData decrypts the data with the key derived from the salt (part of data) and the password.
pub fn decrypt_data(password: &str, mut data: impl Read) -> Result<Vec<u8>> {
    // Parse the stream label
    let (salt, id, nonce) = parse_stream_label(&mut data)?;

    if id != AES_GCM && id != C20P1305 && id != PBKDF2_AESGCM {
        return Err(anyhow!("payload: invalid encryption algorithm ID"));
    }

    // Derive the encryption key
    let key = if id == PBKDF2_AESGCM { pbkdf2_id_key(password.as_bytes(), &salt) } else { argon2_id_key(password.as_bytes(), &salt)? };

    // Initialize the decryption stream
    let stream = dare_stream(id, &key)?;

    // Initialize a decryption reader
    let mut dec_reader = stream.decrypt_reader(data, &nonce, None);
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

