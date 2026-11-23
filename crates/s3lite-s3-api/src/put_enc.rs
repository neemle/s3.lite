//! Server-side encryption of a PutObject: SSE-S3 / SSE-KMS / SSE-C wraps the hash reader into the encrypting reader, seals
//! the key into the metadata and the ETag; the reply echoes the SSE parameters.
use s3lite_services::cmd::HostPorts;
use http::HeaderMap;
use crate::chain::{seal_options_index, ArcHashRead, Chain};
use crate::put::Pipeline;
use crate::write::Write;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_services::cmd::{ObjRef, metadata_encrypter, decrypt_e_tag, encrypt_request, EncryptionError, ObjectInfoEncRange};
use s3lite_services::internal::crypto::Type as _;
use s3lite_services::internal::{crypto, hash, http as xhttp};
use s3lite_types::cmd::ObjectInfo;
use s3s::S3Result;
use std::collections::HashMap;
use std::sync::Arc;

/// Wraps the stream into the encryptor when the request (or the bucket default) asks for SSE; returns the object key
/// (all zero without encryption).
pub(crate) async fn encrypt(
    writer: &Write,
    pipe: &mut Pipeline,
    metadata: &mut HashMap<String, String>,
    options: &mut ObjectOptions,
) -> S3Result<crypto::ObjectKey> {
    let none = crypto::ObjectKey::default();
    let raw_ssec = s3lite_services::cmd::is_raw_ssec_replica(&writer.head.headers, writer.trust.replica);
    if raw_ssec || !crypto::requested(&writer.head.headers) {
        return Ok(none);
    }
    check_combination(writer)?;
    let content = Box::new(ArcHashRead(pipe.hash.clone()));
    let (reader, key) = encrypt_request((HostPorts::of(writer.state), &writer.cx.ctx), content, &writer.head, ObjRef { bucket: &writer.bucket, object: &writer.key }, metadata).await.map_err(|error| writer.fail(&error))?;
    let sealed_size = if pipe.size >= 0 { ObjectInfo { size: pipe.size, ..Default::default() }.encrypted_size() } else { -1 };
    // the encrypted bytes are not verified: the content was, one stage earlier
    let stream = Chain::wrap(reader, pipe.hash.clone()).boxed();
    let encrypted = hash::new_reader(&writer.cx.ctx, stream, hash::Options { size: sealed_size, actual_size: pipe.actual, ..Default::default() }).map_err(|error| writer.fail(&error))?;
    pipe.hash = Arc::new(encrypted);
    pipe.preader.with_encryption(pipe.hash.clone(), &key).map_err(|error| writer.fail(&error))?;
    seal_options_index(options, &key);
    options.encrypt_fn = Some(metadata_encrypter(key.clone()));
    Ok(key)
}

/// SSE-C cannot be combined with SSE-S3 / SSE-KMS, and the copy-source variant is not valid on a write.
pub(crate) fn check_combination(writer: &Write) -> S3Result<()> {
    let headers = &writer.head.headers;
    if crypto::SSE_COPY.is_requested(headers) {
        return Err(writer.fail(&anyhow::Error::new(EncryptionError::InvalidEncryptionParameters)));
    }
    let incompatible = crypto::SSEC.is_requested(headers) && (crypto::S3.is_requested(headers) || crypto::S3KMS.is_requested(headers));
    if incompatible {
        return Err(writer.fail(&anyhow::Error::new(crypto::SseError::IncompatibleEncryptionMethod)));
    }
    Ok(())
}

/// The last 32 characters of a random (non-strict) ETag of an SSE-KMS / SSE-C object, which are the plain MD5 part.
fn plain_etag(etag: &str) -> String {
    if etag.len() >= 32 && etag.matches('-').count() != 1 {
        return etag[etag.len() - 32..].to_string();
    }
    etag.to_string()
}

/// The SSE parameters of the stored object as response headers; the ETag shown is the client-visible one.
pub(crate) fn echo(writer: &Write, oi: &mut ObjectInfo, key: &crypto::ObjectKey, out: &mut HeaderMap) {
    let (kind, encrypted) = crypto::is_encrypted(&oi.user_defined);
    if !encrypted {
        return;
    }
    if kind == crypto::S3 {
        xhttp::hdr::set(out, xhttp::AMZ_SERVER_SIDE_ENCRYPTION, xhttp::AMZ_ENCRYPTION_AES);
        oi.e_tag = decrypt_e_tag(key, &ObjectInfo { e_tag: oi.e_tag.clone(), ..Default::default() }).unwrap_or_default();
    } else if kind == crypto::S3KMS {
        kms_headers(oi, out);
        oi.e_tag = plain_etag(&oi.e_tag);
    } else if kind == crypto::SSEC {
        let headers = &writer.head.headers;
        xhttp::hdr::set(out, xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_ALGORITHM, &xhttp::hdr::get(headers, xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_ALGORITHM));
        xhttp::hdr::set(out, xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY_MD5, &xhttp::hdr::get(headers, xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY_MD5));
        oi.e_tag = plain_etag(&oi.e_tag);
    }
}

pub(crate) fn kms_headers(oi: &ObjectInfo, out: &mut HeaderMap) {
    xhttp::hdr::set(out, xhttp::AMZ_SERVER_SIDE_ENCRYPTION, xhttp::AMZ_ENCRYPTION_KMS);
    xhttp::hdr::set(out, xhttp::AMZ_SERVER_SIDE_ENCRYPTION_KMS_ID, &oi.kms_key_id());
    if let Some(context) = oi.user_defined.get(crypto::META_CONTEXT) {
        xhttp::hdr::set(out, xhttp::AMZ_SERVER_SIDE_ENCRYPTION_KMS_CONTEXT, context);
    }
}
