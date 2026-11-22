//! Items lowered out of `cmd/encryption_v1/part_03_impl_object_info` so that the crates form a DAG (services split, phase A).

use s3lite_crypto::internal::crypto::Type;
use crate::cmd::ConfigState;
use std::sync::Arc;
use s3lite_types::cmd::ObjectInfo;
use anyhow::anyhow;
use crate::cmd::decrypt_object_meta_with;
use crate::cmd::hmac_sha256;
use s3lite_ctx::Ctx;
use s3lite_sio as sio;
use s3lite_crypto::internal::crypto;
use crate::internal::logger;
use s3lite_ports::cmd::engine_vocab::ObjectMetaEncryptFn;

// For encrypted objects, the ETag sent by client if available
// is stored in encrypted form in the backend. Decrypt the ETag
// if ETag was previously encrypted.
pub async fn get_decrypted_e_tag(config: &ConfigState, headers: &::http::HeaderMap, obj_info: &ObjectInfo, copy_source: bool) -> String {
    let mut key: [u8; 32] = [0u8; 32];
    // If ETag is contentMD5Sum return it as is.
    if obj_info.e_tag.len() == 32 {
        return obj_info.e_tag.clone();
    }

    if crypto::is_multi_part(&obj_info.user_defined) {
        return obj_info.e_tag.clone();
    }

    if crypto::SSE_COPY.is_requested(headers) {
        match crypto::SSE_COPY.parse_http(headers) {
            Ok(k) => key = k,
            Err(_) => return obj_info.e_tag.clone(),
        }
    }

    // As per AWS S3 Spec, ETag for SSE-C encrypted objects need not be MD5Sum of the data.
    // Since server side copy with same source and dest just replaces the ETag, we save
    // encrypted content MD5Sum as ETag for both SSE-C and SSE-KMS, we standardize the ETag
    // encryption across SSE-C and SSE-KMS, and only return last 32 bytes for SSE-C
    if (crypto::SSEC.is_encrypted(&obj_info.user_defined) || crypto::S3KMS.is_encrypted(&obj_info.user_defined)) && !copy_source {
        return obj_info.e_tag[obj_info.e_tag.len().saturating_sub(32)..].to_string();
    }

    let Ok(object_encryption_key) =
        decrypt_object_meta_with(config, &key[..], &obj_info.bucket, &obj_info.name, &obj_info.user_defined).await
    else {
        return obj_info.e_tag.clone();
    };
    try_decrypt_e_tag(&object_encryption_key, &obj_info.e_tag, true)
}

// helper to decrypt Etag given object encryption key and encrypted ETag
pub fn try_decrypt_e_tag(key: &[u8], encrypted_e_tag: &str, is_sses3: bool) -> String {
    // ETag for SSE-C or SSE-KMS encrypted objects need not be content MD5Sum.While encrypted
    // md5sum is stored internally, return just the last 32 bytes of hex-encoded and
    // encrypted md5sum string for SSE-C
    if !is_sses3 {
        return encrypted_e_tag[encrypted_e_tag.len() - 32..].to_string();
    }
    let mut object_key = crypto::ObjectKey([0u8; 32]);
    let n = std::cmp::min(32, key.len());
    object_key.0[..n].copy_from_slice(&key[..n]);
    let Ok(enc_bytes) = hex::decode(encrypted_e_tag) else {
        return encrypted_e_tag.to_string();
    };
    let Ok(etag_bytes) = object_key.unseal_e_tag(&enc_bytes) else {
        return encrypted_e_tag.to_string();
    };
    hex::encode(etag_bytes)
}

// metadataEncrypter returns a function that will read data from input,
// encrypt it using the provided key and return the result.
// 0 sized inputs are passed through.
pub fn metadata_encrypter(key: crypto::ObjectKey) -> ObjectMetaEncryptFn {
    Arc::new(move |base_key: &str, data: &[u8]| -> Vec<u8> {
        if data.is_empty() {
            return data.to_vec();
        }
        let mut buffer: Vec<u8> = Vec::new();
        let mac_sum = hmac_sha256(&key.0[..], base_key.as_bytes());
        if sio::encrypt(&mut buffer, &mut std::io::Cursor::new(data), sio::Config { key: mac_sum, ..Default::default() }).is_err() {
            logger::critical_if(&Ctx::default(), Some(anyhow!("unable to encrypt using object key")), &[]);
        }
        buffer
    })
}
