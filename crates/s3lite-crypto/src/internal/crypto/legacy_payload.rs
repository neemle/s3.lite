#![allow(unused, dead_code)] #![warn(unused_must_use)]
//! Reader of the legacy password protected payload format (salt | algorithm id | nonce | DARE stream, key derived
//! with argon2id or PBKDF2). The server only reads it: legacy at-rest IAM and config objects were written in this
//! format (`services::iam_object_store::decryptDataWith` tries it with the root credential before the KMS).
use hmac::KeyInit as _;
use anyhow::{anyhow, Error, Result};
use std::io::Read;

const aesGcm: u8 = 0x00; // argon2idAESGCM
const c20p1305: u8 = 0x01; // argon2idChaCHa20Poly1305
const pbkdf2AESGCM: u8 = 0x02; // FIPS: pbkdf2 (HMAC-SHA256, 8192 rounds) + AES-256-GCM
const pbkdf2Cost: u32 = 8192;


/// dareStream is the single seam to the sio DARE implementation: the stream (AEAD) for an algorithm ID.
fn dareStream(id: u8, key: &[u8]) -> Result<s3lite_sio::Stream> {
    match id {
        aesGcm | pbkdf2AESGCM => s3lite_sio::AES_256_GCM.Stream(key),
        c20p1305 => s3lite_sio::ChaCha20Poly1305.Stream(key),
        _ => Err(anyhow!("payload: invalid encryption algorithm ID")),
    }
}

/// IsEncrypted reports whether data is encrypted (madmin-go encrypt.go): more than 32 bytes and a known
/// AEAD id right behind the 32 byte salt.
pub fn IsEncrypted(data: &[u8]) -> bool {
    if data.len() <= 32 {
        return false;
    }
    let b = data[32];
    b == pbkdf2AESGCM || b == aesGcm || b == c20p1305
}

/// pbkdf2.Key(password, salt, 8192, 32, sha256.New)
fn pbkdf2IDKey(password: &[u8], salt: &[u8]) -> [u8; 32] {
    use hmac::{Hmac, Mac};
    type HmacSha256 = Hmac<sha2::Sha256>;
    // one output block (32 bytes == hash size): U1 = PRF(P, S || INT(1)), Ui = PRF(P, Ui-1), T = U1 ^ ... ^ Uc
    let prf = HmacSha256::new_from_slice(password).expect("hmac accepts any key length");
    let mut u = {
        let mut m = prf.clone();
        m.update(salt);
        m.update(&1u32.to_be_bytes());
        m.finalize().into_bytes()
    };
    let mut t = u;
    for _ in 1..pbkdf2Cost {
        let mut m = prf.clone();
        m.update(&u);
        u = m.finalize().into_bytes();
        for (a, b) in t.iter_mut().zip(u.iter()) {
            *a ^= *b;
        }
    }
    let mut out = [0u8; 32];
    out.copy_from_slice(&t);
    out
}

/// argonErr reports a failure of the key derivation (invalid parameters, salt too short).
fn argonErr(e: argon2::Error) -> Error {
    anyhow!("payload: argon2: {e}")
}

/// Derives a 32 byte key from the password and salt: argon2.IDKey(password, salt, 1, 64*1024, 4, 32).
fn argon2IDKey(password: &[u8], salt: &[u8]) -> Result<[u8; 32]> {
    // argon2.IDKey(password, salt, time=1, memory=64*1024 KiB, threads=4, keyLen=32)
    let params = argon2::Params::new(64 * 1024, 1, 4, Some(32)).map_err(argonErr)?;
    let a2 = argon2::Argon2::new(argon2::Algorithm::Argon2id, argon2::Version::V0x13, params);
    let mut key = [0u8; 32];
    a2.hash_password_into(password, salt, &mut key).map_err(argonErr)?;
    Ok(key)
}

/// ErrMaliciousData indicates that the stream cannot be decrypted by provided credentials.
pub fn ErrMaliciousData() -> Error {
    anyhow!("sio: data is not authentic")
}

/// ErrUnexpectedHeader indicates that the data stream returned unexpected header
pub fn ErrUnexpectedHeader() -> Error {
    anyhow!("payload: data stream contains unexpected header")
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

    if id != aesGcm && id != c20p1305 && id != pbkdf2AESGCM {
        return Err(anyhow!("payload: invalid encryption algorithm ID"));
    }

    // Derive the encryption key
    let key = if id == pbkdf2AESGCM { pbkdf2IDKey(password.as_bytes(), &salt) } else { argon2IDKey(password.as_bytes(), &salt)? };

    // Initialize the decryption stream
    let stream = dareStream(id, &key)?;

    // Initialize a decryption reader
    let mut decReader = stream.DecryptReader(data, &nonce, None);
    let mut out = Vec::new();
    decReader.read_to_end(&mut out).map_err(decryptError)?;
    Ok(out)
}

/// decryptError maps the failure of the decrypting reader: authenticity failures (`InvalidData`) are malicious data,
/// IO failures of the wrapped source pass through.
fn decryptError(e: std::io::Error) -> Error {
    if e.kind() == std::io::ErrorKind::InvalidData {
        ErrMaliciousData()
    } else {
        anyhow::Error::new(e)
    }
}

