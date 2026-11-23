use anyhow::anyhow;
use crate::internal::config;
use s3lite_bucket_types::bucket_meta_ports::BucketMetadataRegistry;
use s3lite_crypto::internal::crypto::Type;
use s3lite_hash::internal::etag;
use s3lite_host_ports::host::HostPorts;
use s3lite_kernel::pkg::env;
use s3lite_types::reloc::usage_cache::LegacyUsageCache;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use crate::cmd::EncryptionError;
use anyhow::Error;
use s3lite_types::cmd::ObjectInfo;
use crate::cmd::ReqHead;
use s3lite_types::domain::types::RequestError;
use anyhow::Result;
use s3lite_types::reloc::api_errors::TamperError;
use crate::cmd::get_decrypted_e_tag;
use crate::cmd::is_replica_trusted;
use s3lite_ctx::Ctx;
use s3lite_crypto::internal::crypto;
use crate::internal::http as xhttp;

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


pub use s3lite_ports::cmd::engine_vocab::ObjectMetaEncryptFn;
