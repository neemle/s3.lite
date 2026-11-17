//! Server-side encryption of a PutObject: SSE-S3 / SSE-KMS / SSE-C wraps the hash reader into the encrypting reader, seals
//! the key into the metadata and the ETag; the reply echoes the SSE parameters.
use crate::chain::{seal_options_index, ArcHashRead, Chain};
use crate::put::Pipeline;
use crate::write::Write;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_services::cmd::{ObjRef, metadataEncrypter, DecryptETag, EncryptRequest, EncryptionError, ObjectInfoEncRange};
use s3lite_services::internal::crypto::Type as _;
use s3lite_services::internal::{crypto, hash, http as xhttp};
use s3lite_services::vendor::net_http as nh;
use s3lite_types::cmd::ObjectInfo;
use s3s::S3Result;
use std::collections::HashMap;
use std::sync::Arc;

/// Wraps the stream into the encryptor when the request (or the bucket default) asks for SSE; returns the object key
/// (all zero without encryption).
pub(crate) async fn encrypt(
    w: &Write,
    pipe: &mut Pipeline,
    metadata: &mut HashMap<String, String>,
    opts: &mut ObjectOptions,
) -> S3Result<crypto::ObjectKey> {
    let none = crypto::ObjectKey::default();
    let raw_ssec = s3lite_services::cmd::isRawSSECReplica(&w.shim.Header, w.trust.replica);
    if raw_ssec || !crypto::Requested(&w.shim.Header.to_header_map()) {
        return Ok(none);
    }
    check_combination(w)?;
    let content = Box::new(ArcHashRead(pipe.hash.clone()));
    let (reader, key) = EncryptRequest(&w.state.cfg, content, &w.shim, ObjRef { bucket: &w.bucket, object: &w.key }, metadata).await.map_err(|e| w.fail(&e))?;
    let sealed_size = if pipe.size >= 0 { ObjectInfo { Size: pipe.size, ..Default::default() }.EncryptedSize() } else { -1 };
    // the encrypted bytes are not verified: the content was, one stage earlier
    let stream = Chain::wrap(reader, pipe.hash.clone()).boxed();
    let encrypted = hash::NewReader(&w.cx.ctx, stream, sealed_size, "", "", pipe.actual).map_err(|e| w.fail(&e))?;
    pipe.hash = Arc::new(encrypted);
    pipe.preader.WithEncryption(pipe.hash.clone(), &key).map_err(|e| w.fail(&e))?;
    seal_options_index(opts, &key);
    opts.EncryptFn = Some(metadataEncrypter(key.clone()));
    Ok(key)
}

/// SSE-C cannot be combined with SSE-S3 / SSE-KMS, and the copy-source variant is not valid on a write.
pub(crate) fn check_combination(w: &Write) -> S3Result<()> {
    let h = &w.shim.Header;
    if crypto::SSECopy.IsRequested(&h.to_header_map()) {
        return Err(w.fail(&anyhow::Error::new(EncryptionError::InvalidEncryptionParameters)));
    }
    let incompatible = crypto::SSEC.IsRequested(&h.to_header_map()) && (crypto::S3.IsRequested(&h.to_header_map()) || crypto::S3KMS.IsRequested(&h.to_header_map()));
    if incompatible {
        return Err(w.fail(&anyhow::Error::new(crypto::SseError::IncompatibleEncryptionMethod)));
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
pub(crate) fn echo(w: &Write, oi: &mut ObjectInfo, key: &crypto::ObjectKey, out: &mut dyn nh::ResponseWriter) {
    let (kind, encrypted) = crypto::IsEncrypted(&oi.UserDefined);
    if !encrypted {
        return;
    }
    if kind == crypto::S3 {
        out.Header().Set(xhttp::AmzServerSideEncryption, xhttp::AmzEncryptionAES);
        oi.ETag = DecryptETag(key, &ObjectInfo { ETag: oi.ETag.clone(), ..Default::default() }).unwrap_or_default();
    } else if kind == crypto::S3KMS {
        kms_headers(oi, out);
        oi.ETag = plain_etag(&oi.ETag);
    } else if kind == crypto::SSEC {
        let h = &w.shim.Header;
        out.Header().Set(xhttp::AmzServerSideEncryptionCustomerAlgorithm, &h.Get(xhttp::AmzServerSideEncryptionCustomerAlgorithm));
        out.Header().Set(xhttp::AmzServerSideEncryptionCustomerKeyMD5, &h.Get(xhttp::AmzServerSideEncryptionCustomerKeyMD5));
        oi.ETag = plain_etag(&oi.ETag);
    }
}

pub(crate) fn kms_headers(oi: &ObjectInfo, out: &mut dyn nh::ResponseWriter) {
    out.Header().Set(xhttp::AmzServerSideEncryption, xhttp::AmzEncryptionKMS);
    out.Header().Set(xhttp::AmzServerSideEncryptionKmsID, &oi.KMSKeyID());
    if let Some(context) = oi.UserDefined.get(crypto::MetaContext) {
        out.Header().Set(xhttp::AmzServerSideEncryptionKmsContext, context);
    }
}
