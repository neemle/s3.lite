use s3lite_api_vocabulary::ENCRYPT_BUFFER_SIZE;
use s3lite_api_vocabulary::ENCRYPT_BUFFER_THRESHOLD;
use std::collections::HashMap;
use s3lite_service_core::cmd::ObjRef;
use s3lite_types::cmd::ObjectInfo;
use s3lite_ports::cmd::ObjectOptions;
use s3lite_service_core::cmd::ReqHead;
use anyhow::Result;
use s3lite_service_core::cmd::SealRequest;
use s3lite_service_core::cmd::kind_is;
use s3lite_service_core::cmd::new_encrypt_metadata_with;
use s3lite_service_core::cmd::new_encrypt_reader;
use crate::parse_sse_customer_request;
use std::io::Read;
use tokio_util::sync::CancellationToken;
use s3lite_kernel::domain::kernel::pathx;
use s3lite_sio as sio;
use s3lite_crypto::internal::crypto;
use s3lite_crypto::internal::kms;





// set new encryption metadata from http request headers for SSE-C and generated key from KMS in the case of
// SSE-S3
pub async fn set_encryption_metadata(config: &ConfigState, request_head: &ReqHead, bucket: &str, object: &str, metadata: &mut HashMap<String, String>) -> Result<()> {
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
pub async fn encrypt_request(env: (&ConfigState, &Ctx), content: Box<dyn Read + Send>, request_head: &ReqHead, target: ObjRef<'_>, metadata: &mut HashMap<String, String>) -> Result<(Box<dyn Read + Send>, crypto::ObjectKey)> {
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





// checkSSECReadKey authenticates a supplied SSE-C read key against the sealed
// object key when a read has no data from which to build a decryptor.
pub fn check_ssec_read_key(headers: &::http::HeaderMap, oi: &ObjectInfo, options: &ObjectOptions) -> Result<()> {
    if options.no_decryption || options.transition.restore_request.is_some() || !crypto::SSEC.is_encrypted(&oi.user_defined) {
        return Ok(());
    }
    if crypto::SSE_COPY.is_requested(headers) {
        crypto::SSE_COPY.unseal_object_key(headers, &oi.user_defined, &oi.bucket, &oi.name)?;
        Ok(())
    } else if crypto::SSEC.is_requested(headers) {
        crypto::SSEC.unseal_object_key(headers, &oi.user_defined, &oi.bucket, &oi.name)?;
        Ok(())
    } else {
        Ok(())
    }
}









