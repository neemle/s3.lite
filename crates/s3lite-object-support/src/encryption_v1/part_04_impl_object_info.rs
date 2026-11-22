use std::sync::Arc;
use std::collections::HashMap;
use s3lite_types::cmd::MetaDecrypter;
use s3lite_types::cmd::ObjectInfo;
use crate::ObjectMetaDecryptFn;
use s3lite_ports::cmd::ObjectMetaEncryptFn;
use s3lite_service_core::cmd::Result;
use anyhow::anyhow;
use s3lite_service_core::cmd::decrypt_object_meta_with;
use s3lite_service_core::cmd::enc_log_if;
use s3lite_service_core::cmd::hmac_sha256;
use s3lite_service_core::cmd::kind_is;
use s3lite_service_core::cmd::metadata_encrypter;
use s3lite_sio;
use s3lite_crypto::internal::crypto;
use s3lite_hash::internal::hash;

#[async_trait::async_trait]
pub trait ObjectInfoMetaCrypt {
    fn metadata_decrypter(&self, config: &'static ConfigState, headers: &::http::HeaderMap) -> ObjectMetaDecryptFn;
    async fn decrypt_parts_checksums(&mut self, config: &'static ConfigState, headers: &::http::HeaderMap);
    async fn decrypt_checksum(&self, config: &'static ConfigState, headers: &::http::HeaderMap) -> Result<Vec<u8>>;
    async fn metadata_encrypt_fn(&self, config: &ConfigState, headers: &::http::HeaderMap) -> Result<Option<ObjectMetaEncryptFn>>;
    async fn decrypt_checksums(&self, config: &'static ConfigState, part: i32, headers: &::http::HeaderMap) -> (Option<HashMap<String, String>>, bool);
}

#[async_trait::async_trait]
impl ObjectInfoMetaCrypt for ObjectInfo {
    // metadataDecrypter reverses metadataEncrypter.
    fn metadata_decrypter(&self, config: &'static ConfigState, headers: &::http::HeaderMap) -> ObjectMetaDecryptFn {
        let object_info = self.clone();
        let headers = headers.clone();
        Arc::new(move |base_key: String, input: Vec<u8>| {
            let object_info = object_info.clone();
            let headers = headers.clone();
            Box::pin(async move { decrypt_meta(config, &object_info, &headers, (&base_key, input)).await }) as futures::future::BoxFuture<'static, Result<Vec<u8>>>
        })
    }

    // decryptPartsChecksums will attempt to decrypt and decode part checksums, and save
    // only the decrypted part checksum values on ObjectInfo directly.
    // if part > 0, and we have the checksum for the part that will be returned.
    async fn decrypt_parts_checksums(&mut self, config: &'static ConfigState, headers: &::http::HeaderMap) {
        let mut data = self.checksum.clone();
        if data.is_empty() {
            return;
        }
        let (_, encrypted) = crypto::is_encrypted(&self.user_defined);
        if encrypted {
            let decrypted = match (self.metadata_decrypter(config, headers))("object-checksum".to_string(), data.clone()).await {
                Ok(decrypted) => decrypted,
                Err(error) => {
                    if !s3lite_errkit::has(&error, &crypto::SseError::SecretKeyMismatch) {
                        enc_log_if(&GLOBAL_CONTEXT, error, &[]);
                    }
                    return;
                }
            };
            data = decrypted;
        }
        let cs = hash::read_part_check_sums(&data);
        if cs.len() == self.parts.len() {
            for i in 0..self.parts.len() {
                self.parts[i].checksums = cs[i].clone();
            }
        }
    }

    // decryptChecksum will attempt to decrypt the ObjectInfo.Checksum, returns the decrypted value
    // An error is only returned if it was encrypted and the decryption failed.
    async fn decrypt_checksum(&self, config: &'static ConfigState, headers: &::http::HeaderMap) -> Result<Vec<u8>> {
        let mut data = self.checksum.clone();
        if data.is_empty() {
            return Ok(data);
        }
        let (_, encrypted) = crypto::is_encrypted(&self.user_defined);
        if encrypted {
            let decrypted = (self.metadata_decrypter(config, headers))("object-checksum".to_string(), data.clone()).await?;
            data = decrypted;
        }
        Ok(data)
    }

    // metadataEncryptFn provides an encryption function for metadata.
    // Will return nil, nil if unencrypted.
    async fn metadata_encrypt_fn(&self, config: &ConfigState, headers: &::http::HeaderMap) -> Result<Option<ObjectMetaEncryptFn>> {
        let (kind, _) = crypto::is_encrypted(&self.user_defined);
        if kind_is(kind, &crypto::SSEC) {
            if crypto::SSE_COPY.is_requested(headers) {
                let key = crypto::SSE_COPY.parse_http(headers)?;
                let object_encryption_key = decrypt_object_meta_with(config, &key[..], &self.bucket, &self.name, &self.user_defined).await?;
                if object_encryption_key.len() == 32 {
                    let mut key = crypto::ObjectKey([0u8; 32]);
                    key.0.copy_from_slice(&object_encryption_key);
                    return Ok(Some(metadata_encrypter(key)));
                }
                return Err(anyhow!("metadataEncryptFn: unexpected key size"));
            }
        } else if kind_is(kind, &crypto::S3) || kind_is(kind, &crypto::S3KMS) {
            let object_encryption_key = decrypt_object_meta_with(config, &[], &self.bucket, &self.name, &self.user_defined).await?;
            if object_encryption_key.len() == 32 {
                let mut key = crypto::ObjectKey([0u8; 32]);
                key.0.copy_from_slice(&object_encryption_key);
                return Ok(Some(metadata_encrypter(key)));
            }
            return Err(anyhow!("metadataEncryptFn: unexpected key size"));
        }

        Ok(None)
    }

    // decryptChecksums will attempt to decode checksums and return it/them if set.
    // if part > 0, and we have the checksum for the part that will be returned.
    // Returns whether the checksum (main part 0) is a multipart checksum.
    async fn decrypt_checksums(&self, config: &'static ConfigState, part: i32, headers: &::http::HeaderMap) -> (Option<HashMap<String, String>>, bool) {
        let mut data = self.checksum.clone();
        if data.is_empty() {
            return (None, false);
        }
        if part > 0 && !crypto::SSEC.is_encrypted(&self.user_defined) {
            // already decrypted in ToObjectInfo for multipart objects
            for pi in self.parts.iter() {
                if pi.number as i32 == part {
                    return (pi.checksums.clone(), true);
                }
            }
        }
        let (_, encrypted) = crypto::is_encrypted(&self.user_defined);
        if encrypted {
            let decrypted = match (self.metadata_decrypter(config, headers))("object-checksum".to_string(), data.clone()).await {
                Ok(decrypted) => decrypted,
                Err(error) => {
                    if !s3lite_errkit::has(&error, &crypto::SseError::SecretKeyMismatch) {
                        enc_log_if(&GLOBAL_CONTEXT, error, &[]);
                    }
                    return (None, part > 0);
                }
            };
            data = decrypted;
        }
        hash::read_check_sums(&data, part as i64)
    }
}

// decryptSealedMetaWith unseals the object key of `o` (with the SSE-C customer key `key`, empty for the other kinds) and
// decrypts `input`, which was sealed by `metadataEncrypter` under `baseKey`; `cfg` holds the KMS it unseals with.
async fn decrypt_sealed_meta_with(config: &ConfigState, object_info: &ObjectInfo, key: &[u8], base_key: &str, input: &[u8]) -> Result<Vec<u8>> {
    let key = decrypt_object_meta_with(config, key, &object_info.bucket, &object_info.name, &object_info.user_defined).await?;
    open_sealed_meta(&key, base_key, input)
}

fn open_sealed_meta(key: &[u8], base_key: &str, input: &[u8]) -> Result<Vec<u8>> {
    let mac_sum = hmac_sha256(key, base_key.as_bytes());
    sio::decrypt_buffer(None, input, sio::Config { key: mac_sum, ..Default::default() })
}

// decryptObjectMetaNoHeader: `ObjectInfo::metadataDecrypter` for a caller that holds no request header, run to completion
// (the port `MetaDecrypter` of s3lite-types is synchronous, see `ObjectInfo::decryptStoredPartsChecksumsWith`).
// `ssecKey` is the customer key of an SSE-C object or empty.
pub fn decrypt_object_meta_no_header(config: &ConfigState, oi: &ObjectInfo, ssec_key: &[u8], base_key: &str, input: Vec<u8>) -> Result<Vec<u8>> {
    if input.is_empty() {
        return Ok(input);
    }
    s3lite_rt::block_on(decrypt_sealed_meta_with(config, oi, ssec_key, base_key, &input))
}

// The configuration state (it owns the KMS) opens the sealed checksums of the objects `ToObjectInfo` converts.
impl s3lite_types::cmd::MetaDecrypter for ConfigState {
    fn decrypt_object_meta(&self, oi: &ObjectInfo, ssec_key: &[u8], base_key: &str, input: Vec<u8>) -> Result<Vec<u8>> {
        decrypt_object_meta_no_header(self, oi, ssec_key, base_key, input)
    }
}

/// Decrypts the sealed metadata `input` of the object with the key of the client; empty input stays empty.
async fn decrypt_meta(config: &'static ConfigState, object_info: &ObjectInfo, headers: &::http::HeaderMap, (base_key, input): (&str, Vec<u8>)) -> Result<Vec<u8>> {
    if input.is_empty() {
        return Ok(input);
    }
    let key = client_key_of(headers)?;
    decrypt_sealed_meta_with(config, object_info, &key, base_key, &input).await
}

/// The key the client sent for the object: the copy source key, else the SSE-C key (none when it cannot be parsed).
fn client_key_of(headers: &::http::HeaderMap) -> Result<Vec<u8>> {
    if crypto::SSE_COPY.is_requested(headers) {
        return Ok(crypto::SSE_COPY.parse_http(headers)?[..].to_vec());
    }
    Ok(crypto::SSEC.parse_http(headers).map(|key| key[..].to_vec()).unwrap_or_default())
}
