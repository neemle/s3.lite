use crate::cmd::*;
use crate::prelude::*;
use std::collections::HashMap;
use crate::cmd::{
    ObjectInfoMetaCrypt, ObjectMetaDecryptFn, decrypt_object_meta_with,
    enc_log_if, kind_is, metadata_encrypter,
};
use s3lite_types::cmd::ObjectInfo;
use anyhow::{Result, anyhow};
use s3lite_crypto::internal::crypto;
use s3lite_hash::internal::hash;
use s3lite_ports::cmd::engine_vocab::ObjectMetaEncryptFn;
use std::sync::Arc;
use crate::cmd::encryption_v1::decrypt_meta::decrypt_meta;

#[async_trait::async_trait]
impl ObjectInfoMetaCrypt for ObjectInfo {
    // metadataDecrypter reverses metadataEncrypter.
    fn metadata_decrypter(&self, config: HostPorts<'static>, headers: &::http::HeaderMap) -> ObjectMetaDecryptFn {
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
    async fn decrypt_parts_checksums(&mut self, config: HostPorts<'static>, headers: &::http::HeaderMap) {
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
    async fn decrypt_checksum(&self, config: HostPorts<'static>, headers: &::http::HeaderMap) -> Result<Vec<u8>> {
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
    async fn metadata_encrypt_fn(&self, config: HostPorts<'_>, headers: &::http::HeaderMap) -> Result<Option<ObjectMetaEncryptFn>> {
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
    async fn decrypt_checksums(&self, config: HostPorts<'static>, part: i32, headers: &::http::HeaderMap) -> (Option<HashMap<String, String>>, bool) {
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
