//! The digest a bucket configuration request promises for its body (the old `validateLengthAndChecksum`):
//! `Content-MD5` or a full-object `x-amz-checksum-*` header is required, and the body must match it. s3s does not
//! verify either, so the front parks the body bytes of the requests that need it in the request extensions (`RawBody`).
use crate::ctx::Cx;
use base64::Engine as _;
use bytes::Bytes;
use md5::{Digest, Md5};
use s3lite_http::internal::http as xhttp;
use s3lite_services::internal::hash;
use s3lite_types::reloc::api_errors::{ERR_BAD_DIGEST, ERR_MISSING_CONTENT_MD5};
use s3s::{S3Request, S3Result};

/// The request body as the client sent it (set by the front for a plain, not aws-chunked body of a bounded size).
#[derive(Clone)]
pub(crate) struct RawBody(pub Bytes);

type Hasher = Box<dyn digest::DynDigest + Send>;

/// The digest and the hasher the headers promise: none when the checksum arrives in a trailer.
enum Promise {
    Missing,
    Trailing,
    Digest(Hasher, Vec<u8>),
}

/// The request carries a digest of its body (otherwise `MissingContentMD5`) and the captured body matches it
/// (otherwise `BadDigest`).
pub(crate) fn require<T>(context: &Cx, request: &S3Request<T>) -> S3Result<()> {
    match promise(context) {
        Promise::Missing => Err(context.deny(ERR_MISSING_CONTENT_MD5)),
        Promise::Trailing => Ok(()),
        Promise::Digest(hasher, want) => match request.extensions.get::<RawBody>() {
            Some(raw) if !matches(hasher, &want, &raw.0) => Err(context.deny(ERR_BAD_DIGEST)),
            _ => Ok(()),
        },
    }
}

fn promise(context: &Cx) -> Promise {
    let map = &context.head.headers;
    let md5 = xhttp::hdr::get(map, xhttp::CONTENT_MD5);
    if !md5.is_empty() {
        let decoded = base64::engine::general_purpose::STANDARD.decode(&md5);
        return decoded.map_or(Promise::Missing, |want| Promise::Digest(Box::new(Md5::new()), want));
    }
    let Ok(Some(cs)) = hash::get_content_checksum(map) else {
        return Promise::Missing;
    };
    // A checksum returned by get_content_checksum has an algorithm and has passed validation.
    if cs.type_.trailing() {
        return Promise::Trailing;
    }
    let hasher = crate::sure::sure(cs.type_.hasher().ok_or("a request checksum has a supported algorithm"));
    Promise::Digest(hasher, cs.raw)
}

fn matches(mut hasher: Hasher, want: &[u8], body: &[u8]) -> bool {
    hasher.update(body);
    hasher.finalize().as_ref() == want
}

#[cfg(test)]
mod tests;
