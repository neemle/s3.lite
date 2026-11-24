//! PORT OF go-src/internal/config/crypto.go (175 lines)
#![warn(unused_must_use)]
use crate::prelude::*;

use std::io::Read;
use crate::internal::kms;
// TODO(port): github.com/secure-io/sio-go (DARE stream cipher) has no mapping yet; assumed crate::sio
use crate::sio;

/// The version of the format of an encrypted config.
const VERSION: u8 = 1;
/// The largest size of the metadata of an encrypted config.
const MAX_METADATA_SIZE: u32 = 1 << 20;

/// EncryptBytes encrypts the plaintext with a key managed by KMS.
/// The context is bound to the returned ciphertext.
///
/// The same context must be provided when decrypting the
/// ciphertext.
pub async fn encrypt_bytes(k: &kms::KMS, plaintext: &[u8], context: &kms::Context) -> Result<Vec<u8>> {
    encrypt(k, Box::new(std::io::Cursor::new(plaintext.to_vec())), context).await.and_then(read_all)
}

/// DecryptBytes decrypts the ciphertext using a key managed by the KMS.
/// The same context that have been used during encryption must be
/// provided.
pub async fn decrypt_bytes(k: &kms::KMS, ciphertext: &[u8], associated_data: &kms::Context) -> Result<Vec<u8>> {
    // context.Context dropped
    decrypt(k, Box::new(std::io::Cursor::new(ciphertext.to_vec())), associated_data).await.and_then(read_all)
}

/// Everything the reader gives.
fn read_all(mut reader: Box<dyn Read + Send>) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    reader.read_to_end(&mut out).map(|_| out).map_err(anyhow::Error::from)
}

/// Encrypt encrypts the plaintext with a key managed by KMS.
/// The context is bound to the returned ciphertext.
///
/// The same context must be provided when decrypting the
/// ciphertext.
async fn encrypt(k: &kms::KMS, plaintext: Box<dyn Read + Send>, ctx: &kms::Context) -> Result<Box<dyn Read + Send>> {
    use rand::Rng;
    // TODO(port): sioutil.NativeAES()
    let algorithm = [sio::CHA_CHA20_POLY1305, sio::AES_256_GCM][usize::from(sio::sioutil::native_aes())];

    // TODO(port): kms call is sync here; may be async in the kms port
    let key = k.generate_key(&mut kms::GenerateKeyRequest { associated_data: ctx.clone(), ..Default::default() }).await;
    // (A key of the KMS has the size of the key of the cipher, and the metadata is serialized: only the KMS can fail.)
    key.and_then(|key| {
        algorithm.stream(&key.plaintext).and_then(|stream| {
            let mut nonce = vec![0u8; stream.nonce_size()];
            rand::rng().fill_bytes(&mut nonce);
            serde_json::to_vec(&EncryptedObject { key_id: key.key_id.clone(), kms_key: key.ciphertext, algorithm: algorithm.clone(), nonce: nonce.clone() })
                .map_err(anyhow::Error::from)
                .map(|metadata| Box::new(std::io::Cursor::new(encrypted_header(&metadata)).chain(stream.encrypt_reader(plaintext, &nonce, None))) as Box<dyn Read + Send>)
        })
    })
}

/// The version, the size of the metadata and the metadata of an encrypted config.
fn encrypted_header(metadata: &[u8]) -> Vec<u8> {
    let mut header = Vec::with_capacity(5 + metadata.len());
    header.push(VERSION);
    header.extend_from_slice(&(metadata.len() as u32).to_le_bytes());
    header.extend_from_slice(metadata);
    header
}

/// Decrypt decrypts the ciphertext using a key managed by the KMS.
/// The same context that have been used during encryption must be
/// provided.
async fn decrypt(k: &kms::KMS, mut ciphertext: Box<dyn Read + Send>, associated_data: &kms::Context) -> Result<Box<dyn Read + Send>> {
    // ctx.Err() check dropped with context.Context
    let mut header = [0u8; 5];
    ciphertext.read_exact(&mut header)?;
    if header[0] != VERSION {
        return Err(anyhow!("config: unknown ciphertext version {}", header[0]));
    }
    let size = u32::from_le_bytes([header[1], header[2], header[3], header[4]]);
    if size > MAX_METADATA_SIZE {
        return Err(anyhow!("config: encryption metadata is too large"));
    }

    let mut metadata_buffer = vec![0u8; size as usize];
    ciphertext.read_exact(&mut metadata_buffer)?;
    let metadata: EncryptedObject = serde_json::from_slice(&metadata_buffer)?;

    // TODO(port): kms call is sync here; may be async in the kms port
    let key = k.decrypt(&kms::DecryptRequest {
        name: metadata.key_id.clone(),
        ciphertext: metadata.kms_key.clone(),
        associated_data: associated_data.clone(), ..Default::default()
    }).await?;
    metadata.algorithm.stream(&key).and_then(|stream| {
        if stream.nonce_size() != metadata.nonce.len() {
            return Err(anyhow::Error::new(sio::NOT_AUTHENTIC));
        }
        Ok(Box::new(stream.decrypt_reader(ciphertext, &metadata.nonce, None)) as Box<dyn Read + Send>)
    })
}

mod b64bytes {
    use base64::Engine as _;
    pub fn serialize<S: serde::Serializer>(bytes: &Vec<u8>, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&base64::engine::general_purpose::STANDARD.encode(bytes))
    }
    pub fn deserialize<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Vec<u8>, D::Error> {
        use serde::Deserialize;
        let encoded = String::deserialize(deserializer)?;
        base64::engine::general_purpose::STANDARD.decode(encoded.as_bytes()).map_err(serde::de::Error::custom)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename = "encryptedObject")]
pub struct EncryptedObject {
    #[serde(rename = "keyid")]
    pub key_id: String,
    #[serde(rename = "kmskey", with = "b64bytes")]
    pub kms_key: Vec<u8>,

    #[serde(rename = "algorithm")]
    pub algorithm: sio::Algorithm,
    #[serde(rename = "nonce", with = "b64bytes")]
    pub nonce: Vec<u8>,
}

#[cfg(test)]
mod tests;
