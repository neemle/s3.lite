//! How a request authenticates (the values of the `authType` and `signatureversion` condition keys of the bucket policy):
//! the type of the authorization of a request given as plain parts. The signatures themselves are verified by s3s (the S3
//! surface) and by `sigv4_verify` (admin and STS).
use super::super::*;
use crate::internal::http as xhttp;
use s3lite_urlkit as url;

/// SigV4 and SigV2 algorithm names, and the payload hashes of the streaming uploads.
pub const signV4Algorithm: &str = "AWS4-HMAC-SHA256";
pub const signV2Algorithm: &str = "AWS";
pub(crate) const streamingContentSHA256: &str = "STREAMING-AWS4-HMAC-SHA256-PAYLOAD";
pub(crate) const streamingContentSHA256Trailer: &str = "STREAMING-AWS4-HMAC-SHA256-PAYLOAD-TRAILER";
pub const unsignedPayloadTrailer: &str = "STREAMING-UNSIGNED-PAYLOAD-TRAILER";

// Authorization type.
//
//go:generate stringer -type=authType -trimprefix=authType $GOFILE
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[repr(i64)]
pub enum authType {
    // List of all supported auth types.
    authTypeUnknown = 0,
    authTypeAnonymous,
    authTypePresigned,
    authTypePresignedV2,
    authTypePostPolicy,
    authTypeStreamingSigned,
    authTypeSigned,
    authTypeSignedV2,
    authTypeJWT,
    authTypeSTS,
    authTypeStreamingSignedTrailer,
    authTypeStreamingUnsignedTrailer,
}

// The type of the authorization of a request given as plain parts: its method, headers and parsed query (None when the query
// does not parse). The order of the checks is the one of the old request-based function.
pub(crate) fn classifyAuthType(method: &str, header: &::http::HeaderMap, form: Option<&url::Values>) -> authType {
    let Some(form) = form else {
        return authTypeUnknown;
    };
    let (authorization, sha256) = (xhttp::hdr::get(header, xhttp::Authorization), xhttp::hdr::get(header, xhttp::AmzContentSha256));
    let put = method == "PUT";
    let rules = [
        (!authorization.starts_with(signV4Algorithm) && authorization.starts_with(signV2Algorithm), authTypeSignedV2),
        (form.contains_key(xhttp::AmzAccessKeyID), authTypePresignedV2),
        (put && sha256 == streamingContentSHA256, authTypeStreamingSigned),
        (put && sha256 == streamingContentSHA256Trailer, authTypeStreamingSignedTrailer),
        (put && sha256 == unsignedPayloadTrailer, authTypeStreamingUnsignedTrailer),
        (authorization.starts_with(signV4Algorithm), authTypeSigned),
        (form.contains_key(xhttp::AmzCredential), authTypePresigned),
        (authorization.starts_with(jwtAlgorithm), authTypeJWT),
        (isPostPolicyForm(method, &xhttp::hdr::get(header, xhttp::ContentType)), authTypePostPolicy),
        (form.contains_key(xhttp::Action), authTypeSTS),
        (!header.contains_key(xhttp::Authorization), authTypeAnonymous),
    ];
    rules.into_iter().find_map(|(hit, kind)| hit.then_some(kind)).unwrap_or(authTypeUnknown)
}

// Whether the method and the content type are the ones of a POST policy form.
fn isPostPolicyForm(method: &str, contentType: &str) -> bool {
    let Ok(mediaType) = contentType.parse::<mime::Mime>() else {
        return false;
    };
    mediaType.essence_str() == mime::MULTIPART_FORM_DATA.essence_str() && method == "POST"
}
