use std::sync::Arc;
use std::collections::HashMap;
use s3lite_types::cmd::MetaDecrypter;
use s3lite_types::cmd::ObjectInfo;
use s3lite_service_core::cmd::ObjectInfoMetaCrypt;
use s3lite_service_core::cmd::ObjectMetaDecryptFn;
use s3lite_ports::cmd::ObjectMetaEncryptFn;
use anyhow::Result;
use anyhow::anyhow;
use s3lite_service_core::cmd::decrypt_object_meta_with;
use s3lite_service_core::cmd::enc_log_if;
use s3lite_service_core::cmd::hmac_sha256;
use s3lite_service_core::cmd::kind_is;
use s3lite_service_core::cmd::metadata_encrypter;
use s3lite_sio as sio;
use s3lite_crypto::internal::crypto;
use s3lite_hash::internal::hash;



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
