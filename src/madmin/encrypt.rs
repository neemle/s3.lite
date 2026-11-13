#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)]
//! madmin-go v3 encrypt.go: EncryptData / DecryptData (argon2id key derivation + sio-go STREAM).
use crate::prelude::*;
use std::io::Read;

const aesGcm: u8 = 0x00;
const c20p1305: u8 = 0x01;

/// Derives a 32 byte key from the password and salt: argon2.IDKey(password, salt, 1, 64*1024, 4, 32).
fn argon2IDKey(password: &[u8], salt: &[u8]) -> Result<[u8; 32]> {
    // argon2.IDKey(password, salt, time=1, memory=64*1024 KiB, threads=4, keyLen=32)
    let params = argon2::Params::new(64 * 1024, 1, 4, Some(32)).map_err(|e| anyhow!("madmin: argon2: {}", e))?;
    let a2 = argon2::Argon2::new(argon2::Algorithm::Argon2id, argon2::Version::V0x13, params);
    let mut key = [0u8; 32];
    a2.hash_password_into(password, salt, &mut key).map_err(|e| anyhow!("madmin: argon2: {}", e))?;
    Ok(key)
}

/// EncryptData encrypts the data with an key derived from password.
///
/// It is safe to use the same password for multiple encryption operations.
pub fn EncryptData(password: &str, data: &[u8]) -> Result<Vec<u8>> {
    use rand::RngCore;
    let mut salt = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut salt);

    // derive an encryption key from the master key and the nonce
    let key = argon2IDKey(password.as_bytes(), &salt)?;

    let (id, stream) = if crate::sio::sioutil::NativeAES() {
        (aesGcm, crate::sio::AES_256_GCM.Stream(&key)?)
    } else {
        (c20p1305, crate::sio::ChaCha20Poly1305.Stream(&key)?)
    };

    let mut nonce = vec![0u8; stream.NonceSize()];
    rand::thread_rng().fill_bytes(&mut nonce);

    // ciphertext = salt || AEAD ID | nonce | encrypted data
    let cLen = salt.len() + 1 + nonce.len() + data.len() + stream.Overhead();
    let mut ciphertext: Vec<u8> = Vec::with_capacity(cLen);
    ciphertext.extend_from_slice(&salt);
    ciphertext.push(id);
    ciphertext.extend_from_slice(&nonce);

    let mut encryptedReader = stream.EncryptReader(std::io::Cursor::new(data), &nonce, None);
    encryptedReader.read_to_end(&mut ciphertext)?;
    Ok(ciphertext)
}

/// ErrMaliciousData indicates that the stream cannot be decrypted by provided credentials.
pub fn ErrMaliciousData() -> Error {
    anyhow!("sio: data is not authentic")
}

/// ErrUnexpectedHeader indicates that the data stream returned unexpected header
pub fn ErrUnexpectedHeader() -> Error {
    anyhow!("madmin: data stream contains unexpected header")
}

fn parseStreamLabel(r: &mut impl Read) -> Result<([u8; 32], u8, Vec<u8>)> {
    let mut salt = [0u8; 32];
    let mut id = [0u8; 1];
    r.read_exact(&mut salt).map_err(|_| ErrUnexpectedHeader())?;
    r.read_exact(&mut id).map_err(|_| ErrUnexpectedHeader())?;
    let mut nonce = vec![0u8; 8];
    r.read_exact(&mut nonce).map_err(|_| ErrUnexpectedHeader())?;
    Ok((salt, id[0], nonce))
}

/// DecryptData decrypts the data with the key derived from the salt (part of data) and the password.
pub fn DecryptData(password: &str, mut data: impl Read) -> Result<Vec<u8>> {
    // Parse the stream label
    let (salt, id, nonce) = parseStreamLabel(&mut data)?;

    // Derive the encryption key
    let key = argon2IDKey(password.as_bytes(), &salt)?;

    // Initialize the decryption stream
    let stream = match id {
        aesGcm => crate::sio::AES_256_GCM.Stream(&key)?,
        c20p1305 => crate::sio::ChaCha20Poly1305.Stream(&key)?,
        _ => return Err(anyhow!("madmin: invalid encryption algorithm ID")),
    };

    // Initialize a decryption reader
    let mut decReader = stream.DecryptReader(data, &nonce, None);
    let mut out = Vec::new();
    decReader.read_to_end(&mut out).map_err(|e| {
        if e.kind() == std::io::ErrorKind::InvalidData {
            ErrMaliciousData()
        } else {
            anyhow::Error::new(e)
        }
    })?;
    Ok(out)
}
