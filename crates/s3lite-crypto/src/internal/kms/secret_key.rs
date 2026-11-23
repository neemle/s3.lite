//! PORT OF go-src/internal/kms/secret-key.go (312 lines)
#![warn(unused_must_use)]
use rand::TryRng as _;
use crate::internal::kms::conn::{BUILTIN, DEK};
use crate::internal::kms::errors::{ERR_DECRYPT, ERR_KEY_EXISTS, ERR_KEY_NOT_FOUND, ERR_NOT_SUPPORTED};
use crate::internal::kms::kms::{
    CreateKeyRequest, DEFAULT_LATENCY_BUCKETS, DecryptRequest, GenerateKeyRequest, KMS,
    ListRequest, MACRequest,
};
use base64::Engine as _;
use crate::internal::crypto::Type as _;
use crate::internal::kms::conn::Conn as Kms;
use rand::TryRng as _;
use rustls_pki_types::pem::PemObject as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use anyhow::anyhow;
use crate::prelude::Result;
use serde::Deserialize;
use std::collections::HashMap;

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

 // kms::Error (shadows prelude::Error)
use std::sync::atomic::AtomicU64;
use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::Engine;
use hmac::Mac;
use crate::internal::crypto::hmac_sha256;
use super::conn::Conn;
use crate::internal::admin_types;

// The cipher a stored data key ciphertext was sealed with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum SecretKeyType {
    #[default]
    Aes256,
    ChaCha20,
}

// sioutil.Random(N)
fn random_bytes<const N: usize>() -> [u8; N] {
    let mut buffer = [0u8; N];
    rand::rngs::SysRng.try_fill_bytes(&mut buffer).expect("operating system randomness");
    buffer
}


// ParseSecretKey parses s as <key-id>:<base64> and returns a
// KMS that uses s as builtin single key as KMS implementation.
pub fn parse_secret_key(text: &str) -> Result<Box<KMS>> {
    let parts: Vec<&str> = text.splitn(2, ':').collect();
    if parts.len() != 2 {
        return Err(anyhow!("kms: invalid secret key format"));
    }

    let (key_id, b64_key) = (parts[0], parts[1]);
    let key = base64::engine::general_purpose::STANDARD.decode(b64_key)?;
    new_builtin(key_id, &key)
}

// NewBuiltin returns a single-key KMS that derives new DEKs from the
// given key.
pub fn new_builtin(key_id: &str, key: &[u8]) -> Result<Box<KMS>> {
    if key.len() != 32 {
        return Err(anyhow!("kms: invalid key length {}", key.len()));
    }
    Ok(Box::new(KMS {
        type_: BUILTIN,
        default_key: key_id.to_string(),
        conn: Box::new(SecretKey {
            key_id: key_id.to_string(),
            key: key.to_vec(),
        }),
        req_ok: AtomicU64::new(0),
        req_err: AtomicU64::new(0),
        req_fail: AtomicU64::new(0),
        latency_buckets: DEFAULT_LATENCY_BUCKETS.clone(),
        latency: (0..DEFAULT_LATENCY_BUCKETS.len()).map(|_| AtomicU64::new(0)).collect(),
    }))
}

// secretKey is a KMS implementation that derives new DEKs
// from a single key.
#[derive(Clone)]
pub(crate) struct SecretKey {
    pub key_id: String,
    pub key: Vec<u8>,
}

// NOTE: context.Context parameters are dropped (see PORTING.md).
#[async_trait::async_trait]
impl Conn for SecretKey {
    // Version returns the version of the builtin KMS.
    async fn version(&self) -> Result<String> {
        Ok("v1".to_string())
    }

    // APIs returns an error since the builtin KMS does not provide a list of APIs.
    async fn ap_is(&self) -> Result<Vec<admin_types::KMSAPI>> {
        Err(ERR_NOT_SUPPORTED.into())
    }

    // Status returns a set of endpoints and their KMS status. Since, the builtin KMS is not
    // external it returns "127.0.0.1: online".
    async fn status(&self) -> Result<HashMap<String, admin_types::ItemState>> {
        let mut map = HashMap::new();
        map.insert("127.0.0.1".to_string(), admin_types::ITEM_ONLINE);
        Ok(map)
    }

    // ListKeys returns a list of keys with metadata. The builtin KMS consists of just a single key.
    async fn list_keys(&self, request: &ListRequest) -> Result<(Vec<admin_types::KMSKeyInfo>, String)> {
        if self.key_id.starts_with(&request.prefix) && self.key_id.starts_with(&request.continue_at) {
            return Ok((
                vec![admin_types::KMSKeyInfo { name: self.key_id.clone(), ..Default::default() }],
                String::new(),
            ));
        }
        Ok((Vec::new(), String::new()))
    }

    // CreateKey returns ErrKeyExists unless req.Name is equal to the secretKey name.
    // The builtin KMS does not support creating multiple keys.
    async fn create_key(&self, request: &CreateKeyRequest) -> Result<()> {
        if request.name != self.key_id {
            return Err(ERR_NOT_SUPPORTED.into());
        }
        Err(ERR_KEY_EXISTS.into())
    }

    // GenerateKey decrypts req.Ciphertext. The key name req.Name must match the key
    // name of the secretKey.
    //
    // The returned DEK is encrypted using AES-GCM and the ciphertext format is compatible
    // with KES.
    async fn generate_key(&self, request: &GenerateKeyRequest) -> Result<DEK> {
        if request.name != self.key_id {
            return Err(ERR_KEY_NOT_FOUND.into());
        }
        let associated_data = request.associated_data.marshal_text()?;

        let random: [u8; RAND_SIZE] = random_bytes();
        let (iv, nonce) = split_trailer(&random);

        let mut prf = hmac_sha256(&self.key);
        prf.update(&iv);
        let aead = Aes256Gcm::new(&prf.finalize().into_bytes());

        let plaintext: [u8; 32] = random_bytes();
        let mut ciphertext = aead
            .encrypt(&Nonce::from(nonce), Payload { msg: &plaintext, aad: &associated_data })
            .expect("encrypting a 32 byte data key"); // aes_gcm::Error does not implement std::error::Error
        ciphertext.extend_from_slice(&random);
        Ok(DEK {
            key_id: request.name.clone(),
            version: 0,
            plaintext: plaintext.to_vec(),
            ciphertext: ciphertext,
        })
    }

    // Decrypt decrypts req.Ciphertext. The key name req.Name must match the key
    // name of the secretKey.
    //
    // Decrypt supports decryption of binary-encoded ciphertexts, as produced by KES
    // and legacy JSON formatted ciphertexts.
    async fn decrypt(&self, request: &DecryptRequest) -> Result<Vec<u8>> {
        if request.name != self.key_id {
            return Err(ERR_KEY_NOT_FOUND.into());
        }

        let (ciphertext, key_type) = parse_ciphertext(&request.ciphertext);
        if ciphertext.len() < RAND_SIZE {
            // A stored data key without its IV/nonce trailer cannot be authentic (the slicing below would panic).
            return Err(ERR_DECRYPT.into());
        }
        let (ciphertext, random) = (
            &ciphertext[..ciphertext.len() - RAND_SIZE],
            &ciphertext[ciphertext.len() - RAND_SIZE..],
        );
        let (iv, nonce) = split_trailer(random);

        let associated_data = request.associated_data.marshal_text().unwrap_or_default();

        let parts = SealedParts { iv, nonce, ciphertext, aad: &associated_data };
        match key_type {
            SecretKeyType::Aes256 => decrypt_aes256_gcm(&self.key, &parts),
            SecretKeyType::ChaCha20 => decrypt_cha_cha20_poly1305(&self.key, &parts),
        }
    }

    // MAC generate hmac for the request
    async fn mac(&self, request: &MACRequest) -> Result<Vec<u8>> {
        let mut mac = hmac_sha256(&self.key);
        mac.update(&request.message);
        Ok(mac.finalize().into_bytes().to_vec())
    }
}

// The IV and nonce a data key ciphertext ends with: 16 + 12 random bytes.
const RAND_SIZE: usize = 28;

// Splits the IV (16 bytes) and the nonce (12 bytes) off the trailer of a data key ciphertext.
fn split_trailer(random: &[u8]) -> ([u8; 16], [u8; 12]) {
    (std::array::from_fn(|index| random[index]), std::array::from_fn(|index| random[16 + index]))
}

// SealedParts are the pieces of a stored data key needed to open it.
struct SealedParts<'a> {
    iv: [u8; 16],
    nonce: [u8; 12],
    ciphertext: &'a [u8],
    aad: &'a [u8],
}

// decryptAes256Gcm opens the data key sealed with AES-256-GCM under an HMAC-SHA-256 derived key.
fn decrypt_aes256_gcm(key: &[u8], parts: &SealedParts) -> Result<Vec<u8>> {
    let mut mac = hmac_sha256(key);
    mac.update(&parts.iv);
    let aead = Aes256Gcm::new(&mac.finalize().into_bytes());
    aead.decrypt(&Nonce::from(parts.nonce), Payload { msg: parts.ciphertext, aad: parts.aad }).map_err(|_| ERR_DECRYPT.into())
}

// decryptChaCha20Poly1305 opens the data key sealed with ChaCha20-Poly1305 under an HChaCha20 derived key.
fn decrypt_cha_cha20_poly1305(key: &[u8], parts: &SealedParts) -> Result<Vec<u8>> {
    use chacha20poly1305::aead::array::Array;
    use chacha20poly1305::{ChaCha20Poly1305, KeyInit as _};
    // chacha20.HChaCha20(s.key, iv)
    let sealing_key = chacha20::hchacha::<chacha20::R20>(&Array::from_fn(|index| key[index]), &Array::from(parts.iv));
    let aead = ChaCha20Poly1305::new(&Array::from_fn(|index| sealing_key[index]));
    aead.decrypt(&chacha20poly1305::Nonce::from(parts.nonce), Payload { msg: parts.ciphertext, aad: parts.aad }).map_err(|_| ERR_DECRYPT.into())
}

// parseCiphertext parses and converts a ciphertext into
// the format expected by a secretKey.
//
// Previous implementations of the secretKey produced a structured
// ciphertext. parseCiphertext converts all previously generated
// formats into the expected format.
pub(crate) fn parse_ciphertext(bytes: &[u8]) -> (Vec<u8>, SecretKeyType) {
    if bytes.len() == 0 {
        return (bytes.to_vec(), SecretKeyType::Aes256);
    }

    if bytes[0] == b'{' && bytes[bytes.len() - 1] == b'}' {
        // JSON object
        let mut ciphertext = Ciphertext::default();
        if let Err(_err) = ciphertext.unmarshal_json(bytes) {
            // It may happen that a random ciphertext starts with '{' and ends with '}'.
            // In such a case, parsing will fail but we must not return an error. Instead
            // we return the ciphertext as it is.
            return (bytes.to_vec(), SecretKeyType::Aes256);
        }

        let mut output: Vec<u8> = Vec::new();
        output.extend_from_slice(&ciphertext.bytes);
        output.extend_from_slice(&ciphertext.iv);
        output.extend_from_slice(&ciphertext.nonce);
        return (output, ciphertext.algorithm);
    }
    (bytes.to_vec(), SecretKeyType::Aes256)
}

// ciphertext is a structure that contains the encrypted
// bytes and all relevant information to decrypt these
// bytes again with a cryptographic key.
#[derive(Clone, Default)]
pub(crate) struct Ciphertext {
    pub(crate) algorithm: SecretKeyType,
    pub id: String,
    pub iv: Vec<u8>,
    pub nonce: Vec<u8>,
    pub bytes: Vec<u8>,
}

mod b64vec {
    use base64::Engine;
    use serde::{Deserialize, Deserializer};

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<u8>, D::Error> {
        let encoded: Option<String> = Option::deserialize(deserializer)?;
        match encoded {
            None => Ok(Vec::new()),
            Some(encoded) => base64::engine::general_purpose::STANDARD
                .decode(encoded)
                .map_err(serde::de::Error::custom),
        }
    }
}

const IV_SIZE: usize = 16;
const NONCE_SIZE: usize = 12;

const AES256GCM: &str = "AES-256-GCM-HMAC-SHA-256";
const CHACHA20POLY1305: &str = "ChaCha20Poly1305";

#[derive(Deserialize, Default)]
#[serde(rename = "ciphertextJSON")]
struct CiphertextJSON {
    #[serde(rename = "aead", default)]
    algorithm: String,
    #[serde(rename = "id", default)]
    id: String,
    #[serde(rename = "iv", default, deserialize_with = "b64vec::deserialize")]
    iv: Vec<u8>,
    #[serde(rename = "nonce", default, deserialize_with = "b64vec::deserialize")]
    nonce: Vec<u8>,
    #[serde(rename = "bytes", default, deserialize_with = "b64vec::deserialize")]
    bytes: Vec<u8>,
}

impl Ciphertext {
    // UnmarshalJSON parses the given text as JSON-encoded
    // ciphertext.
    //
    // UnmarshalJSON provides backward-compatible unmarsahaling
    // of existing ciphertext. In the past, ciphertexts were
    // JSON-encoded. Now, ciphertexts are binary-encoded.
    // Therefore, there is no MarshalJSON implementation.
    pub fn unmarshal_json(&mut self, text: &[u8]) -> Result<()> {
        let value: CiphertextJSON = match serde_json::from_slice(text) {
            Ok(value) => value,
            Err(_) => return Err(ERR_DECRYPT.into()),
        };

        let known = value.algorithm == AES256GCM || value.algorithm == CHACHA20POLY1305;
        if !known || value.iv.len() != IV_SIZE || value.nonce.len() != NONCE_SIZE {
            return Err(ERR_DECRYPT.into());
        }

        self.algorithm = if value.algorithm == AES256GCM { SecretKeyType::Aes256 } else { SecretKeyType::ChaCha20 };
        self.id = value.id;
        self.iv = value.iv;
        self.nonce = value.nonce;
        self.bytes = value.bytes;
        Ok(())
    }
}
