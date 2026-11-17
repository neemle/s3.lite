//! The digest a bucket configuration request promises for its body (the old `validateLengthAndChecksum`):
//! `Content-MD5` or a full-object `x-amz-checksum-*` header is required, and the body must match it. s3s does not
//! verify either, so the front parks the body bytes of the requests that need it in the request extensions (`RawBody`).
use crate::ctx::Cx;
use base64::Engine as _;
use bytes::Bytes;
use md5::{Digest, Md5};
use s3lite_http::internal::http as xhttp;
use s3lite_services::internal::hash;
use s3lite_types::reloc::api_errors::{ErrBadDigest, ErrMissingContentMD5};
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
pub(crate) fn require<T>(cx: &Cx, req: &S3Request<T>) -> S3Result<()> {
    match promise(cx) {
        Promise::Missing => Err(cx.deny(ErrMissingContentMD5)),
        Promise::Trailing => Ok(()),
        Promise::Digest(hasher, want) => match req.extensions.get::<RawBody>() {
            Some(raw) if !matches(hasher, &want, &raw.0) => Err(cx.deny(ErrBadDigest)),
            _ => Ok(()),
        },
    }
}

fn promise(cx: &Cx) -> Promise {
    let header = &cx.shim.Header;
    let md5 = header.Get(xhttp::ContentMD5);
    let map = header.to_header_map();
    if !md5.is_empty() {
        let decoded = base64::engine::general_purpose::STANDARD.decode(&md5);
        return decoded.map_or(Promise::Missing, |want| Promise::Digest(Box::new(Md5::new()), want));
    }
    let Ok(Some(cs)) = hash::GetContentChecksum(&map) else {
        return Promise::Missing;
    };
    if !cs.Type.IsSet() {
        return Promise::Missing;
    }
    if !cs.Valid() || cs.Type.Trailing() {
        return Promise::Trailing;
    }
    cs.Type
        .Hasher()
        .map_or(Promise::Trailing, |hasher| Promise::Digest(hasher, cs.Raw.clone()))
}

fn matches(mut hasher: Hasher, want: &[u8], body: &[u8]) -> bool {
    hasher.update(body);
    hasher.finalize().as_ref() == want
}
