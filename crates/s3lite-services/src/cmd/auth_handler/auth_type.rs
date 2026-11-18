//! How a request authenticates (the values of the `authType` and `signatureversion` condition keys of the bucket policy):
//! the type of the authorization of a request given as plain parts. The signatures themselves are verified by s3s (the S3
//! surface) and by `sigv4_verify` (admin and STS).
use super::super::*;
use crate::internal::http as xhttp;
use s3lite_urlkit as url;

/// SigV4 and SigV2 algorithm names, and the payload hashes of the streaming uploads.
pub const SIGN_V4_ALGORITHM: &str = "AWS4-HMAC-SHA256";
pub const SIGN_V2_ALGORITHM: &str = "AWS";
pub(crate) const STREAMING_CONTENT_SHA256: &str = "STREAMING-AWS4-HMAC-SHA256-PAYLOAD";
pub(crate) const STREAMING_CONTENT_SHA256_TRAILER: &str = "STREAMING-AWS4-HMAC-SHA256-PAYLOAD-TRAILER";
pub const UNSIGNED_PAYLOAD_TRAILER: &str = "STREAMING-UNSIGNED-PAYLOAD-TRAILER";

// Authorization type.
//
//go:generate stringer -type=authType -trimprefix=authType $GOFILE
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[repr(i64)]
pub enum AuthType {
    // List of all supported auth types.
    AuthTypeUnknown = 0,
    AuthTypeAnonymous,
    AuthTypePresigned,
    AuthTypePresignedV2,
    AuthTypePostPolicy,
    AuthTypeStreamingSigned,
    AuthTypeSigned,
    AuthTypeSignedV2,
    AuthTypeJWT,
    AuthTypeSTS,
    AuthTypeStreamingSignedTrailer,
    AuthTypeStreamingUnsignedTrailer,
}

// The type of the authorization of a request given as plain parts: its method, headers and parsed query (None when the query
// does not parse). The order of the checks is the one of the old request-based function.
pub(crate) fn classify_auth_type(method: &str, header: &::http::HeaderMap, form: Option<&url::Values>) -> AuthType {
    let Some(form) = form else {
        return AuthTypeUnknown;
    };
    let (authorization, sha256) = (xhttp::hdr::get(header, xhttp::AUTHORIZATION), xhttp::hdr::get(header, xhttp::AMZ_CONTENT_SHA256));
    let put = method == "PUT";
    let rules = [
        (!authorization.starts_with(SIGN_V4_ALGORITHM) && authorization.starts_with(SIGN_V2_ALGORITHM), AuthTypeSignedV2),
        (form.contains_key(xhttp::AMZ_ACCESS_KEY_ID), AuthTypePresignedV2),
        (put && sha256 == STREAMING_CONTENT_SHA256, AuthTypeStreamingSigned),
        (put && sha256 == STREAMING_CONTENT_SHA256_TRAILER, AuthTypeStreamingSignedTrailer),
        (put && sha256 == UNSIGNED_PAYLOAD_TRAILER, AuthTypeStreamingUnsignedTrailer),
        (authorization.starts_with(SIGN_V4_ALGORITHM), AuthTypeSigned),
        (form.contains_key(xhttp::AMZ_CREDENTIAL), AuthTypePresigned),
        (authorization.starts_with(JWT_ALGORITHM), AuthTypeJWT),
        (is_post_policy_form(method, &xhttp::hdr::get(header, xhttp::CONTENT_TYPE)), AuthTypePostPolicy),
        (form.contains_key(xhttp::ACTION), AuthTypeSTS),
        (!header.contains_key(xhttp::AUTHORIZATION), AuthTypeAnonymous),
    ];
    rules.into_iter().find_map(|(hit, kind)| hit.then_some(kind)).unwrap_or(AuthTypeUnknown)
}

// Whether the method and the content type are the ones of a POST policy form.
fn is_post_policy_form(method: &str, content_type: &str) -> bool {
    let Ok(media_type) = content_type.parse::<mime::Mime>() else {
        return false;
    };
    media_type.essence_str() == mime::MULTIPART_FORM_DATA.essence_str() && method == "POST"
}
