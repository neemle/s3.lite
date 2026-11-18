//! A user-metadata header whose value is not UTF-8 (`x-amz-meta-bin: \xFF\xFE\xE9\x80ab`). The Go server signs, accepts and
//! stores such a value as its bytes; s3s refuses it twice (its canonical request is text, and so is its metadata). The
//! front therefore checks the signature of such a request itself (`sigv4_verify` works on the bytes of the values) and hands
//! s3s the same request with the value in a form it takes, signed again with the secret key of the account that signed it:
//! the value is kept as the RFC 2047 encoded word of its bytes (`=?UTF-8?B?...?=`), the form a client decodes back to
//! the bytes it sent. Any other request, and any signature that does not verify, goes to s3s as it came (its error follows).
//! A payload that is signed chunk by chunk cannot be signed again (the chunks chain from the signature of the head), so such
//! a request is not changed either.
use crate::call::{Call, SharedCall};
use axum::extract::{Extension, Request};
use axum::middleware::Next;
use axum::response::Response;
use base64::Engine as _;
use http::header::AUTHORIZATION;
use http::{HeaderMap, HeaderName, HeaderValue, Method, Uri};
use s3lite_ctx::Ctx;
use s3lite_services::cmd::sigv4_verify::{Payload, Scope, resign_header_v4, verify_header_v4};
use s3lite_services::cmd::{AuthCtx, ReqHead};
use s3lite_types::reloc::api_errors::ErrNone;

const METADATA_PREFIX: &str = "x-amz-meta-";

/// The middleware: a request with user metadata that is not UTF-8 reaches s3s in a form s3s accepts.
pub(crate) async fn admit(Extension(call): Extension<SharedCall>, mut req: Request, next: Next) -> Response {
    if let Some(raw) = RawMetadata::of(req.headers())
        && let Some(headers) = raw.admitted(&call, (req.method(), req.uri(), req.headers())).await
    {
        *req.headers_mut() = headers;
    }
    next.run(req).await
}

/// The user-metadata headers of a request whose values are not UTF-8.
struct RawMetadata {
    names: Vec<HeaderName>,
}

impl RawMetadata {
    fn of(headers: &HeaderMap) -> Option<RawMetadata> {
        let mut names: Vec<HeaderName> = headers
            .iter()
            .filter(|(name, value)| name.as_str().starts_with(METADATA_PREFIX) && std::str::from_utf8(value.as_bytes()).is_err())
            .map(|(name, _)| name.clone())
            .collect();
        names.dedup();
        (!names.is_empty()).then_some(RawMetadata { names })
    }

    /// The headers of the request with the values s3s accepts and the new signature, when the request is signed correctly
    /// (by the header, with a payload hash the client declared).
    async fn admitted(&self, call: &Call, (method, uri, original): (&Method, &Uri, &HeaderMap)) -> Option<HeaderMap> {
        let scope = Scope { service: "s3", region: "" };
        let (credentials, _, code) = verify_header_v4(&AuthCtx::of(call.state), &Ctx::background(), &call.head, (scope, Payload::Declared)).await;
        if code != ErrNone {
            return None;
        }
        let mut headers = original.clone();
        for name in &self.names {
            let values: Vec<HeaderValue> = original.get_all(name).iter().map(|value| encoded_word_of(value.as_bytes())).collect();
            headers.remove(name);
            for value in values {
                headers.append(name.clone(), value);
            }
        }
        let head = ReqHead::new(method, uri, &headers, &call.head.remote_addr, call.head.secure);
        let authorization = resign_header_v4(&head, &credentials.SecretKey)?;
        headers.insert(AUTHORIZATION, HeaderValue::try_from(authorization).ok()?);
        Some(headers)
    }
}

/// The value s3s stores for the bytes: the encoded word of the bytes, which is what it decodes the header to (the header
/// carries the encoded word of that text, s3s decodes one level).
fn encoded_word_of(raw: &[u8]) -> HeaderValue {
    let engine = base64::engine::general_purpose::STANDARD;
    let stored = format!("=?UTF-8?B?{}?=", engine.encode(raw));
    let header = format!("=?UTF-8?B?{}?=", engine.encode(stored));
    HeaderValue::try_from(header).expect("an encoded word is ASCII")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_user_metadata_that_is_not_utf8_is_raw() {
        let mut headers = HeaderMap::new();
        headers.insert("x-amz-meta-text", HeaderValue::from_bytes("héllo".as_bytes()).unwrap());
        headers.insert("content-disposition", HeaderValue::from_bytes(b"\xFF\xFE").unwrap());
        assert!(RawMetadata::of(&headers).is_none());
        headers.insert("x-amz-meta-bin", HeaderValue::from_bytes(b"\xFF\xFE\xE9\x80ab").unwrap());
        assert_eq!(RawMetadata::of(&headers).unwrap().names, [HeaderName::from_static("x-amz-meta-bin")]);
    }

    #[test]
    fn the_bytes_come_back_from_two_levels_of_encoded_words() {
        let header = encoded_word_of(b"\xFF\xFE\xE9\x80ab");
        let stored = s3s_rfc2047::decode(header.to_str().unwrap()).unwrap().into_owned();
        assert_eq!(stored, "=?UTF-8?B?//7pgGFi?=");
        let bytes = base64::engine::general_purpose::STANDARD.decode(stored.trim_start_matches("=?UTF-8?B?").trim_end_matches("?=")).unwrap();
        assert_eq!(bytes, b"\xFF\xFE\xE9\x80ab");
    }
}
