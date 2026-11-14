//! PORT OF go-src/internal/config/crypto.go (175 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use std::io::Read;
use crate::internal::kms;
// TODO(port): github.com/secure-io/sio-go (DARE stream cipher) has no mapping yet; assumed crate::sio
use crate::sio;

/// EncryptBytes encrypts the plaintext with a key managed by KMS.
/// The context is bound to the returned ciphertext.
///
/// The same context must be provided when decrypting the
/// ciphertext.
pub async fn EncryptBytes(k: &kms::KMS, plaintext: &[u8], context: &kms::Context) -> Result<Vec<u8>> {
    let mut ciphertext = Encrypt(k, Box::new(std::io::Cursor::new(plaintext.to_vec())), context).await?;
    let mut out = Vec::new();
    ciphertext.read_to_end(&mut out)?;
    Ok(out)
}

/// DecryptBytes decrypts the ciphertext using a key managed by the KMS.
/// The same context that have been used during encryption must be
/// provided.
pub async fn DecryptBytes(k: &kms::KMS, ciphertext: &[u8], associatedData: &kms::Context) -> Result<Vec<u8>> {
    // context.Context dropped
    let mut plaintext = Decrypt(k, Box::new(std::io::Cursor::new(ciphertext.to_vec())), associatedData).await?;
    let mut out = Vec::new();
    plaintext.read_to_end(&mut out)?;
    Ok(out)
}

/// Encrypt encrypts the plaintext with a key managed by KMS.
/// The context is bound to the returned ciphertext.
///
/// The same context must be provided when decrypting the
/// ciphertext.
pub async fn Encrypt(k: &kms::KMS, plaintext: Box<dyn Read + Send>, ctx: &kms::Context) -> Result<Box<dyn Read + Send>> {
    let mut algorithm = sio::AES_256_GCM;
    // TODO(port): sioutil.NativeAES()
    if !sio::sioutil::NativeAES() {
        algorithm = sio::ChaCha20Poly1305;
    }

    // TODO(port): kms call is sync here; may be async in the kms port
    let key = k.GenerateKey(&mut kms::GenerateKeyRequest { AssociatedData: ctx.clone(), ..Default::default() }).await?;
    // TODO(port): algorithm.Stream(key.Plaintext)
    let stream = algorithm.Stream(&key.Plaintext)?;
    let mut nonce = vec![0u8; stream.NonceSize()];
    {
        use rand::RngCore;
        rand::thread_rng().fill_bytes(&mut nonce);
    }

    const MaxMetadataSize: usize = 1 << 20; // max. size of the metadata
    const Version: u8 = 1;
    let mut header = [0u8; 5];
    let mut buffer: Vec<u8> = Vec::new();
    let metadata = serde_json::to_vec(&encryptedObject {
        KeyID: key.KeyID.clone(),
        KMSKey: key.Ciphertext.clone(),
        Algorithm: algorithm.clone(),
        Nonce: nonce.clone(),
    })?;
    if metadata.len() > MaxMetadataSize {
        return Err(anyhow!("config: encryption metadata is too large"));
    }
    header[0] = Version;
    header[1..5].copy_from_slice(&(metadata.len() as u32).to_le_bytes());
    buffer.extend_from_slice(&header);
    buffer.extend_from_slice(&metadata);

    // TODO(port): stream.EncryptReader(plaintext, nonce, nil)
    Ok(Box::new(std::io::Cursor::new(buffer).chain(stream.EncryptReader(plaintext, &nonce, None))))
}

/// Decrypt decrypts the ciphertext using a key managed by the KMS.
/// The same context that have been used during encryption must be
/// provided.
pub async fn Decrypt(k: &kms::KMS, mut ciphertext: Box<dyn Read + Send>, associatedData: &kms::Context) -> Result<Box<dyn Read + Send>> {
    // ctx.Err() check dropped with context.Context
    const MaxMetadataSize: u32 = 1 << 20; // max. size of the metadata
    const Version: u8 = 1;

    let mut header = [0u8; 5];
    ciphertext.read_exact(&mut header)?;
    if header[0] != Version {
        return Err(anyhow!("config: unknown ciphertext version {}", header[0]));
    }
    let size = u32::from_le_bytes([header[1], header[2], header[3], header[4]]);
    if size > MaxMetadataSize {
        return Err(anyhow!("config: encryption metadata is too large"));
    }

    let mut metadataBuffer = vec![0u8; size as usize];
    ciphertext.read_exact(&mut metadataBuffer)?;
    let metadata: encryptedObject = serde_json::from_slice(&metadataBuffer)?;

    // TODO(port): kms call is sync here; may be async in the kms port
    let key = k.Decrypt(&kms::DecryptRequest {
        Name: metadata.KeyID.clone(),
        Ciphertext: metadata.KMSKey.clone(),
        AssociatedData: associatedData.clone(), ..Default::default()
    }).await?;
    let stream = metadata.Algorithm.Stream(&key)?;
    if stream.NonceSize() != metadata.Nonce.len() {
        return Err(anyhow::Error::new(sio::NotAuthentic));
    }
    Ok(Box::new(stream.DecryptReader(ciphertext, &metadata.Nonce, None)))
}

mod b64bytes {
    use base64::Engine as _;
    pub fn serialize<S: serde::Serializer>(v: &Vec<u8>, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&base64::engine::general_purpose::STANDARD.encode(v))
    }
    pub fn deserialize<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
        use serde::Deserialize;
        let s = String::deserialize(d)?;
        base64::engine::general_purpose::STANDARD.decode(s.as_bytes()).map_err(serde::de::Error::custom)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct encryptedObject {
    #[serde(rename = "keyid")]
    pub KeyID: String,
    #[serde(rename = "kmskey", with = "b64bytes")]
    pub KMSKey: Vec<u8>,

    #[serde(rename = "algorithm")]
    pub Algorithm: sio::Algorithm,
    #[serde(rename = "nonce", with = "b64bytes")]
    pub Nonce: Vec<u8>,
}
