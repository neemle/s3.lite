//! PORT OF go-src/internal/kms/secret-key.go (312 lines)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use rand::TryRng as _;
use super::*;
use crate::prelude::*;

// Copyright (c) 2015-2021 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU Affero General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU Affero General Public License for more details.
//
// You should have received a copy of the GNU Affero General Public License
// along with this program.  If not, see <http://www.gnu.org/licenses/>.

use super::Error; // kms::Error (shadows prelude::Error)
use std::sync::atomic::AtomicU64;
use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::Engine;
use hmac::{Hmac, Mac};
use rand::Rng;
use sha2::Sha256; // TODO(port): Go uses internal/hash/sha256 (SIMD wrapper); plain sha2 here
use super::conn::conn;
use crate::kms_go::kms as kmsgo; // TODO(port): kms-go/kms
use crate::internal::admin_types;

// sioutil.Random(n)
fn sioutil_Random(n: usize) -> Result<Vec<u8>> {
    let mut b = vec![0u8; n];
    rand::rngs::SysRng.try_fill_bytes(&mut b).expect("operating system randomness");
    Ok(b)
}

// ParseSecretKey parses s as <key-id>:<base64> and returns a
// KMS that uses s as builtin single key as KMS implementation.
pub fn ParseSecretKey(s: &str) -> Result<Box<KMS>> {
    let v: Vec<&str> = s.splitn(2, ':').collect();
    if v.len() != 2 {
        return Err(anyhow!("kms: invalid secret key format"));
    }

    let (keyID, b64Key) = (v[0], v[1]);
    let key = base64::engine::general_purpose::STANDARD.decode(b64Key)?;
    NewBuiltin(keyID, &key)
}

// NewBuiltin returns a single-key KMS that derives new DEKs from the
// given key.
pub fn NewBuiltin(keyID: &str, key: &[u8]) -> Result<Box<KMS>> {
    if key.len() != 32 {
        return Err(anyhow!("kms: invalid key length {}", key.len()));
    }
    Ok(Box::new(KMS {
        Type: Builtin,
        DefaultKey: keyID.to_string(),
        conn: Box::new(secretKey {
            keyID: keyID.to_string(),
            key: key.to_vec(),
        }),
        reqOK: AtomicU64::new(0),
        reqErr: AtomicU64::new(0),
        reqFail: AtomicU64::new(0),
        latencyBuckets: defaultLatencyBuckets.clone(),
        latency: (0..defaultLatencyBuckets.len()).map(|_| AtomicU64::new(0)).collect(),
    }))
}

// secretKey is a KMS implementation that derives new DEKs
// from a single key.
#[derive(Clone)]
pub struct secretKey {
    pub keyID: String,
    pub key: Vec<u8>,
}

// NOTE: context.Context parameters are dropped (see PORTING.md).
#[async_trait::async_trait]
impl conn for secretKey {
    // Version returns the version of the builtin KMS.
    async fn Version(&self) -> Result<String> {
        Ok("v1".to_string())
    }

    // APIs returns an error since the builtin KMS does not provide a list of APIs.
    async fn APIs(&self) -> Result<Vec<admin_types::KMSAPI>> {
        Err(ErrNotSupported.into())
    }

    // Status returns a set of endpoints and their KMS status. Since, the builtin KMS is not
    // external it returns "127.0.0.1: online".
    async fn Status(&self) -> Result<HashMap<String, admin_types::ItemState>> {
        let mut m = HashMap::new();
        m.insert("127.0.0.1".to_string(), admin_types::ItemOnline);
        Ok(m)
    }

    // ListKeys returns a list of keys with metadata. The builtin KMS consists of just a single key.
    async fn ListKeys(&self, req: &ListRequest) -> Result<(Vec<admin_types::KMSKeyInfo>, String)> {
        let s = self;
        if s.keyID.starts_with(&req.Prefix) && s.keyID.starts_with(&req.ContinueAt) {
            return Ok((
                vec![admin_types::KMSKeyInfo { Name: s.keyID.clone(), ..Default::default() }],
                String::new(),
            ));
        }
        Ok((Vec::new(), String::new()))
    }

    // CreateKey returns ErrKeyExists unless req.Name is equal to the secretKey name.
    // The builtin KMS does not support creating multiple keys.
    async fn CreateKey(&self, req: &CreateKeyRequest) -> Result<()> {
        let s = self;
        if req.Name != s.keyID {
            return Err(ErrNotSupported.into());
        }
        Err(ErrKeyExists.into())
    }

    // GenerateKey decrypts req.Ciphertext. The key name req.Name must match the key
    // name of the secretKey.
    //
    // The returned DEK is encrypted using AES-GCM and the ciphertext format is compatible
    // with KES and MinKMS.
    async fn GenerateKey(&self, req: &GenerateKeyRequest) -> Result<DEK> {
        let s = self;
        if req.Name != s.keyID {
            return Err(ErrKeyNotFound.into());
        }
        let associatedData = req.AssociatedData.MarshalText()?;

        const randSize: usize = 28;
        let random = sioutil_Random(randSize)?;
        let (iv, nonce) = (&random[..16], &random[16..]);

        let mut prf = <Hmac<Sha256> as hmac::KeyInit>::new_from_slice(&s.key)?;
        prf.update(iv);
        let key = prf.finalize().into_bytes().to_vec();

        let aead = Aes256Gcm::new_from_slice(&key).map_err(anyhow::Error::new)?;

        let plaintext = sioutil_Random(32)?;
        let mut ciphertext = aead
            .encrypt(&Nonce::try_from(nonce).map_err(anyhow::Error::new)?, Payload { msg: &plaintext, aad: &associatedData })
            .map_err(|e| anyhow!("{}", e))?; // aes_gcm::Error does not implement std::error::Error
        ciphertext.extend_from_slice(&random);
        Ok(DEK {
            KeyID: req.Name.clone(),
            Version: 0,
            Plaintext: plaintext,
            Ciphertext: ciphertext,
        })
    }

    // Decrypt decrypts req.Ciphertext. The key name req.Name must match the key
    // name of the secretKey.
    //
    // Decrypt supports decryption of binary-encoded ciphertexts, as produced by KES
    // and MinKMS, and legacy JSON formatted ciphertexts.
    async fn Decrypt(&self, req: &DecryptRequest) -> Result<Vec<u8>> {
        let s = self;
        if req.Name != s.keyID {
            return Err(ErrKeyNotFound.into());
        }

        const randSize: usize = 28;
        let (ciphertext, keyType) = parseCiphertext(&req.Ciphertext);
        if ciphertext.len() < randSize {
            // A stored data key without its IV/nonce trailer cannot be authentic (the slicing below would panic).
            return Err(ErrDecrypt.into());
        }
        let (ciphertext, random) = (
            &ciphertext[..ciphertext.len() - randSize],
            &ciphertext[ciphertext.len() - randSize..],
        );
        let (iv, nonce) = (&random[..16], &random[16..]);

        let associatedData = req.AssociatedData.MarshalText().unwrap_or_default();

        let parts = SealedParts { iv, nonce, ciphertext, aad: &associatedData };
        if keyType == kmsgo::AES256 {
            decryptAes256Gcm(&s.key, &parts)
        } else if keyType == kmsgo::ChaCha20 {
            decryptChaCha20Poly1305(&s.key, &parts)
        } else {
            Err(ErrDecrypt.into())
        }
    }

    // MAC generate hmac for the request
    async fn MAC(&self, req: &MACRequest) -> Result<Vec<u8>> {
        let s = self;
        let mut mac = <Hmac<Sha256> as hmac::KeyInit>::new_from_slice(&s.key)?;
        mac.update(&req.Message);
        Ok(mac.finalize().into_bytes().to_vec())
    }
}

// SealedParts are the pieces of a stored data key needed to open it.
struct SealedParts<'a> {
    iv: &'a [u8],
    nonce: &'a [u8],
    ciphertext: &'a [u8],
    aad: &'a [u8],
}

// decryptAes256Gcm opens the data key sealed with AES-256-GCM under an HMAC-SHA-256 derived key.
fn decryptAes256Gcm(key: &[u8], p: &SealedParts) -> Result<Vec<u8>> {
    let mut mac = <Hmac<Sha256> as hmac::KeyInit>::new_from_slice(key)?;
    mac.update(p.iv);
    let sealingKey = mac.finalize().into_bytes().to_vec();

    let aead = Aes256Gcm::new_from_slice(&sealingKey).map_err(anyhow::Error::new)?;
    match aead.decrypt(&Nonce::try_from(p.nonce).map_err(anyhow::Error::new)?, Payload { msg: p.ciphertext, aad: p.aad }) {
        Ok(plain) => Ok(plain),
        Err(_) => Err(ErrDecrypt.into()),
    }
}

// decryptChaCha20Poly1305 opens the data key sealed with ChaCha20-Poly1305 under an HChaCha20 derived key.
fn decryptChaCha20Poly1305(key: &[u8], p: &SealedParts) -> Result<Vec<u8>> {
    use chacha20poly1305::{ChaCha20Poly1305, KeyInit as _};
    // chacha20.HChaCha20(s.key, iv)
    let hKey = chacha20poly1305::aead::array::Array::try_from(key).map_err(anyhow::Error::new)?;
    let hIv = chacha20poly1305::aead::array::Array::try_from(p.iv).map_err(anyhow::Error::new)?;
    let sealingKey = chacha20::hchacha::<chacha20::R20>(&hKey, &hIv);
    let aead = ChaCha20Poly1305::new_from_slice(sealingKey.as_slice()).map_err(anyhow::Error::new)?;
    match aead.decrypt(
        &chacha20poly1305::Nonce::try_from(p.nonce).map_err(anyhow::Error::new)?,
        Payload { msg: p.ciphertext, aad: p.aad },
    ) {
        Ok(plain) => Ok(plain),
        Err(_) => Err(ErrDecrypt.into()),
    }
}

// parseCiphertext parses and converts a ciphertext into
// the format expected by a secretKey.
//
// Previous implementations of the secretKey produced a structured
// ciphertext. parseCiphertext converts all previously generated
// formats into the expected format.
pub fn parseCiphertext(b: &[u8]) -> (Vec<u8>, kmsgo::SecretKeyType) {
    if b.len() == 0 {
        return (b.to_vec(), kmsgo::AES256);
    }

    if b[0] == b'{' && b[b.len() - 1] == b'}' {
        // JSON object
        let mut c = ciphertext::default();
        if let Err(err) = c.UnmarshalJSON(b) {
            // It may happen that a random ciphertext starts with '{' and ends with '}'.
            // In such a case, parsing will fail but we must not return an error. Instead
            // we return the ciphertext as it is.
            return (b.to_vec(), kmsgo::AES256);
        }

        let mut b: Vec<u8> = Vec::new();
        b.extend_from_slice(&c.Bytes);
        b.extend_from_slice(&c.IV);
        b.extend_from_slice(&c.Nonce);
        return (b, c.Algorithm);
    }
    (b.to_vec(), kmsgo::AES256)
}

// ciphertext is a structure that contains the encrypted
// bytes and all relevant information to decrypt these
// bytes again with a cryptographic key.
#[derive(Clone, Default)]
pub struct ciphertext {
    pub Algorithm: kmsgo::SecretKeyType,
    pub ID: String,
    pub IV: Vec<u8>,
    pub Nonce: Vec<u8>,
    pub Bytes: Vec<u8>,
}

mod b64vec {
    use base64::Engine;
    use serde::{Deserialize, Deserializer};

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
        let o: Option<String> = Option::deserialize(d)?;
        match o {
            None => Ok(Vec::new()),
            Some(s) => base64::engine::general_purpose::STANDARD
                .decode(s)
                .map_err(serde::de::Error::custom),
        }
    }
}

const IVSize: usize = 16;
const NonceSize: usize = 12;

const AES256GCM: &str = "AES-256-GCM-HMAC-SHA-256";
const CHACHA20POLY1305: &str = "ChaCha20Poly1305";

#[derive(Deserialize, Default)]
struct ciphertextJSON {
    #[serde(rename = "aead", default)]
    Algorithm: String,
    #[serde(rename = "id", default)]
    ID: String,
    #[serde(rename = "iv", default, deserialize_with = "b64vec::deserialize")]
    IV: Vec<u8>,
    #[serde(rename = "nonce", default, deserialize_with = "b64vec::deserialize")]
    Nonce: Vec<u8>,
    #[serde(rename = "bytes", default, deserialize_with = "b64vec::deserialize")]
    Bytes: Vec<u8>,
}

impl ciphertext {
    // UnmarshalJSON parses the given text as JSON-encoded
    // ciphertext.
    //
    // UnmarshalJSON provides backward-compatible unmarsahaling
    // of existing ciphertext. In the past, ciphertexts were
    // JSON-encoded. Now, ciphertexts are binary-encoded.
    // Therefore, there is no MarshalJSON implementation.
    pub fn UnmarshalJSON(&mut self, text: &[u8]) -> Result<()> {
        let value: ciphertextJSON = match serde_json::from_slice(text) {
            Ok(v) => v,
            Err(_) => return Err(ErrDecrypt.into()),
        };

        let known = value.Algorithm == AES256GCM || value.Algorithm == CHACHA20POLY1305;
        if !known || value.IV.len() != IVSize || value.Nonce.len() != NonceSize {
            return Err(ErrDecrypt.into());
        }

        self.Algorithm = if value.Algorithm == AES256GCM { kmsgo::AES256 } else { kmsgo::ChaCha20 };
        self.ID = value.ID;
        self.IV = value.IV;
        self.Nonce = value.Nonce;
        self.Bytes = value.Bytes;
        Ok(())
    }
}
