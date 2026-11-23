use crate::cmd::*;
use crate::prelude::*;
use crate::internal::http as xhttp;
use s3lite_sio as sio;
use std::collections::HashMap;
use crate::cmd::{
    ENCRYPT_BUFFER_SIZE, ENCRYPT_BUFFER_THRESHOLD, EncryptionError, KeyRotation, ObjRef, ReqHead, SealRequest, decrypt_object_meta_with, get_decrypted_e_tag, hmac_sha256, is_replica_trusted, kind_is,
    new_encrypt_metadata_with, new_encrypt_reader, parse_sse_customer_header,
    rotate_key_with_target_with,
};
use s3lite_types::cmd::ObjectInfo;
use anyhow::{Error, Result};
use s3lite_ctx::Ctx;
use tokio_util::sync::CancellationToken;
use s3lite_crypto::internal::{crypto, kms};
use s3lite_hash::internal::etag;
use std::io::Read;
use s3lite_types::domain::types::RequestError;
use s3lite_types::reloc::api_errors::TamperError;
use crate::cmd::encryption_v1::single_sealed_objects::SingleSealedObjects;
use crate::cmd::encryption_v1::rotate_key_request::RotateKeyRequest;

// Go stdlib errors: Is / Join
 // Go path: Join
 // net/http
 // net/http (http.Request)

// Additional s3.lite errors for SSE-C requests.







// DecryptETags decryptes the ETag of all ObjectInfos using the KMS.
//
// It adjusts the size of all encrypted objects since encrypted
// objects are slightly larger due to encryption overhead.
// Further, it decrypts all single-part SSE-S3 encrypted objects
// and formats ETags of SSE-C / SSE-KMS encrypted objects to
// be AWS S3 compliant.
//
// DecryptETags uses a KMS bulk decryption API, if available, which
// is more efficient than decrypting ETags sequentially.
pub async fn decrypt_e_tags(ctx: &CancellationToken, key_manager: Option<&kms::KMS>, objects: &mut [ObjectInfo]) -> Result<()> {
    const BATCH_SIZE: usize = 250; // We process the objects in batches - 250 is a reasonable default.
    for batch in objects.chunks_mut(BATCH_SIZE) {
        decrypt_batch(ctx, key_manager, batch).await?;
    }
    Ok(())
}

pub(super) fn is_single_part_sse_s3(object: &ObjectInfo) -> bool {
    let (kind, ok) = crypto::is_encrypted(&object.user_defined);
    ok && kind_is(kind, &crypto::S3) && !crypto::is_multi_part(&object.user_defined) && etag::parse_text(&object.e_tag).is_ok_and(|e_tag| e_tag.is_encrypted())
}

/// Decrypts the ETags of the SSE-S3 single-part objects of a batch, and adjusts the size and the ETag of all its
/// encrypted objects.
async fn decrypt_batch(ctx: &CancellationToken, key_manager: Option<&kms::KMS>, batch: &mut [ObjectInfo]) -> Result<()> {
    let sealed = SingleSealedObjects::collect(batch);
    // If there are no SSE-S3 single-part objects we can skip the decryption process.
    // For all SSE-S3 single-part objects we have to fetch their decryption keys. We do this using
    // a Bulk-Decryption API call, if available.
    let keys = if sealed.indexes.is_empty() {
        Vec::new()
    } else {
        crypto::S3.unseal_object_keys(ctx.clone(), key_manager, crypto::SealedBatch { metadata: &sealed.metadata, buckets: &sealed.buckets, objects: &sealed.names }).await?
    };

    // Now, we have to decrypt the ETags of SSE-S3 single-part
    // objects and adjust the size and ETags of all encrypted
    // objects.
    let mut keys = keys.into_iter();
    for (index, object) in batch.iter_mut().enumerate() {
        object.size = object.get_actual_size()?;
        if !crypto::is_encrypted(&object.user_defined).1 {
            continue;
        }
        let mut e_tag = etag::parse_text(&object.e_tag)?;
        if sealed.indexes.contains(&index) {
            e_tag = etag::decrypt(&keys.next().unwrap().0[..], e_tag)?;
        }
        object.e_tag = e_tag.format().string();
    }
    Ok(())
}

// ParseSSECustomerRequest parses the SSE-C header fields of the provided request.
// It returns the client provided key on success.
pub fn parse_sse_customer_request(request_head: &ReqHead) -> Result<Vec<u8>> {
    parse_sse_customer_header(&request_head.headers)
}

// This function rotates old to new key.
pub async fn rotate_key(config: HostPorts<'_>, ctx: &Ctx, request: RotateKeyRequest<'_>, metadata: &mut HashMap<String, String>) -> Result<()> {
    let RotateKeyRequest { old_key, new_key_id, new_key, bucket, object, crypto_ctx } = request;
    let (kind, _) = crypto::is_encrypted(metadata);
    let replace_context = !crypto_ctx.is_empty();
    let rotation = KeyRotation { old_key, target_kind: kind, new_key_id, new_key, bucket, object, crypto_ctx, replace_context };
    rotate_key_with_target_with(config, ctx, rotation, metadata).await
}

// set new encryption metadata from http request headers for SSE-C and generated key from KMS in the case of
// SSE-S3
pub async fn set_encryption_metadata(config: HostPorts<'_>, request_head: &ReqHead, bucket: &str, object: &str, metadata: &mut HashMap<String, String>) -> Result<()> {
    let mut key: Vec<u8> = Vec::new();
    let mut key_id = String::new();
    let mut kms_ctx = kms::Context::default();
    let (kind, _) = crypto::is_requested(&request_head.headers);
    if kind_is(kind, &crypto::SSEC) {
        key = parse_sse_customer_request(request_head)?;
    } else if kind_is(kind, &crypto::S3KMS) {
        let (parsed_key_id, parsed_context) = crypto::S3KMS.parse_http(Some(&request_head.headers))?;
        key_id = parsed_key_id;
        kms_ctx = parsed_context.unwrap_or_default();
    }
    new_encrypt_metadata_with(config, SealRequest { kind, key_id: &key_id, key: &key, bucket, object, crypto_ctx: kms_ctx }, metadata).await?;
    Ok(())
}

// EncryptRequest takes the client provided content and encrypts the data
// with the client provided key. It also marks the object as client-side-encrypted
// and sets the correct headers.
pub async fn encrypt_request(env: (HostPorts<'_>, &Ctx), content: Box<dyn Read + Send>, request_head: &ReqHead, target: ObjRef<'_>, metadata: &mut HashMap<String, String>) -> Result<(Box<dyn Read + Send>, crypto::ObjectKey)> {
    let mut content = content;
    if request_head.content_length > ENCRYPT_BUFFER_THRESHOLD {
        // The encryption reads in blocks of 64KB.
        // We add a buffer on bigger files to reduce the number of syscalls upstream.
        content = Box::new(std::io::BufReader::with_capacity(ENCRYPT_BUFFER_SIZE as usize, content));
    }

    let mut key: Vec<u8> = Vec::new();
    let mut key_id = String::new();
    let mut kms_ctx = kms::Context::default();
    let (kind, _) = crypto::is_requested(&request_head.headers);
    if kind_is(kind, &crypto::SSEC) {
        key = parse_sse_customer_request(request_head)?;
    }
    if kind_is(kind, &crypto::S3KMS) {
        let (parsed_key_id, parsed_context) = crypto::S3KMS.parse_http(Some(&request_head.headers))?;
        key_id = parsed_key_id;
        kms_ctx = parsed_context.unwrap_or_default();
    }
    new_encrypt_reader(env.0, &env.1.to_token(), content, SealRequest { kind, key_id: &key_id, key: &key, bucket: target.bucket, object: target.object, crypto_ctx: kms_ctx }, metadata).await
}

// Adding support for reader based interface

// DecryptETag decrypts the ETag that is part of given object
// with the given object encryption key.
//
// However, DecryptETag does not try to decrypt the ETag if
// it consists of a 128 bit hex value (32 hex chars) and exactly
// one '-' followed by a 32-bit number.
// This special case addresses randomly-generated ETags generated
// by the s3.lite server when running in non-compat mode. These
// random ETags are not encrypt.
//
// Calling DecryptETag with a non-randomly generated ETag will
// fail.
pub fn decrypt_e_tag(key: &crypto::ObjectKey, object: &ObjectInfo) -> Result<String> {
    let n = object.e_tag.matches('-').count();
    if n > 0 {
        if n != 1 {
            return Err(anyhow::Error::new(TamperError::ObjectTampered));
        }
        let i = object.e_tag.find('-').unwrap();
        if object.e_tag[..i].len() != 32 {
            return Err(anyhow::Error::new(TamperError::ObjectTampered));
        }
        if hex::decode(&object.e_tag[..32]).is_err() {
            return Err(anyhow::Error::new(TamperError::ObjectTampered));
        }
        if object.e_tag[i + 1..].parse::<i32>().is_err() {
            return Err(anyhow::Error::new(TamperError::ObjectTampered));
        }
        return Ok(object.e_tag.clone());
    }

    let etag = hex::decode(&object.e_tag)?;
    let etag = key.unseal_e_tag(&etag)?;
    Ok(hex::encode(etag))
}

// DecryptObjectInfo tries to decrypt the provided object if it is encrypted.
// It fails if the object is encrypted and the HTTP headers don't contain
// SSE-C headers or the object is not encrypted but SSE-C headers are provided. (AWS behavior)
// DecryptObjectInfo returns 'ErrNone' if the object is not encrypted or the
// decryption succeeded.
//
// DecryptObjectInfo also returns whether the object is encrypted or not.
pub async fn decrypt_object_info(env: (HostPorts<'_>, &Ctx), info: &mut ObjectInfo, request_head: Option<&ReqHead>) -> (bool, Option<Error>) {
    let (config, ctx) = env;
    // Directories are never encrypted.
    if info.is_dir {
        return (false, None);
    }
    let Some(request_head) = request_head else {
        return (false, Some(anyhow::Error::new(RequestError::InvalidArgument)));
    };
    let (_, encrypted) = crypto::is_encrypted(&info.user_defined);
    if let Some(error) = invalid_sse_parameters(request_head, encrypted) {
        return (false, Some(error));
    }
    if !encrypted {
        return (false, None);
    }
    if let Some(error) = refused_encrypted_request(info, request_head, ctx) {
        return (true, Some(error));
    }
    let (_, error) = info.decrypted_size();
    if let Some(error) = error {
        return (true, Some(error));
    }
    if !crypto::is_multi_part(&info.user_defined) {
        info.e_tag = get_decrypted_e_tag(config, &request_head.headers, &info.clone(), false).await;
    }
    (true, None)
}

/// The error of a request with SSE parameters that cannot apply to the object.
fn invalid_sse_parameters(request_head: &ReqHead, encrypted: bool) -> Option<Error> {
    let headers = &request_head.headers;
    let invalid = || Some(anyhow::Error::new(EncryptionError::InvalidEncryptionParameters));
    // disallow X-Amz-Server-Side-Encryption header on HEAD and GET
    if (request_head.method == ::http::Method::GET || request_head.method == ::http::Method::HEAD)
        && (crypto::S3.is_requested(headers) || crypto::S3KMS.is_requested(headers)) {
        return invalid();
    }
    if !encrypted && crypto::SSEC.is_requested(headers) && xhttp::hdr::get(headers, xhttp::AMZ_COPY_SOURCE).is_empty() {
        return invalid();
    }
    None
}

/// The error of a request that does not carry the keys to read an encrypted object.
fn refused_encrypted_request(info: &ObjectInfo, request_head: &ReqHead, ctx: &Ctx) -> Option<Error> {
    let headers = &request_head.headers;
    let metadata = &info.user_defined;
    let ssec_requested = crypto::SSEC.is_requested(headers) || crypto::SSE_COPY.is_requested(headers);
    let is_copy = !xhttp::hdr::get(headers, xhttp::AMZ_COPY_SOURCE).is_empty();
    let server_sealed = crypto::S3.is_encrypted(metadata) || crypto::S3KMS.is_encrypted(metadata);
    let refused = (crypto::SSEC.is_encrypted(metadata) && !ssec_requested && !is_replica_trusted(ctx)) || (server_sealed && !is_copy && ssec_requested);
    refused.then(|| anyhow::Error::new(EncryptionError::EncryptedObject))
}

// decryptSealedMetaWith unseals the object key of `o` (with the SSE-C customer key `key`, empty for the other kinds) and
// decrypts `input`, which was sealed by `metadataEncrypter` under `baseKey`; `cfg` holds the KMS it unseals with.
pub(super) async fn decrypt_sealed_meta_with(config: HostPorts<'_>, object_info: &ObjectInfo, key: &[u8], base_key: &str, input: &[u8]) -> Result<Vec<u8>> {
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
pub fn decrypt_object_meta_no_header(config: HostPorts<'_>, oi: &ObjectInfo, ssec_key: &[u8], base_key: &str, input: Vec<u8>) -> Result<Vec<u8>> {
    if input.is_empty() {
        return Ok(input);
    }
    s3lite_rt::block_on(decrypt_sealed_meta_with(config, oi, ssec_key, base_key, &input))
}
