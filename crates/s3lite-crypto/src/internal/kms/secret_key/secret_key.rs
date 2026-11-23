use rand::TryRng as _;
use crate::internal::kms::conn::{BUILTIN, Conn, DEK};
use crate::internal::kms::errors::{ERR_DECRYPT, ERR_KEY_EXISTS, ERR_KEY_NOT_FOUND, ERR_NOT_SUPPORTED};
use crate::internal::kms::kms::{
    CreateKeyRequest, DEFAULT_LATENCY_BUCKETS, DecryptRequest, GenerateKeyRequest, KMS,
    ListRequest, MACRequest,
};
use anyhow::anyhow;
use crate::prelude::Result;
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::atomic::AtomicU64;
use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::Engine;
use hmac::Mac;
use crate::internal::crypto::hmac_sha256;
use crate::internal::admin_types;
use crate::internal::kms::secret_key::secret_key_type::SecretKeyType;
use crate::internal::kms::secret_key::parse_decrypt::{decrypt_aes256_gcm, decrypt_cha_cha20_poly1305, parse_ciphertext, random_bytes, split_trailer};
use crate::internal::kms::secret_key::constants::RAND_SIZE;
use crate::internal::kms::secret_key::sealed_parts::SealedParts;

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
