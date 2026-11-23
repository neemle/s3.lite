//! PORT OF go-src/internal/crypto/header.go (84 lines)
#![warn(unused_must_use)]
use crate::internal::crypto::key;
use crate::internal::crypto::error::SseError;
use crate::internal::crypto::sse::{Type, is_requested};
use base64::Engine as _;
use crate::internal::crypto::sse::Type as _;
use hmac::KeyInit as _;
use md5::Digest as _;
use rand::TryRng as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use anyhow::anyhow;
use crate::prelude::Result;
use crate::internal::http as xhttp;
use md5::{Digest as _, Md5};

// h.Get(key) (Go: http.Header.Get): the first value of the header; "" if missing (or not visible ASCII).
pub(crate) fn header_get(headers: &http::HeaderMap, key: &str) -> String {
    headers.get(key).and_then(|value| value.to_str().ok()).unwrap_or("").to_string()
}

// RemoveSensitiveHeaders removes confidential encryption
// information - e.g. the SSE-C key - from the HTTP headers.
// It has the same semantics as RemoveSensitiveEntries.
pub fn remove_sensitive_headers(headers: &mut http::HeaderMap) {
    headers.remove(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY);
    headers.remove(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_COPY_CUSTOMER_KEY);
    headers.remove(xhttp::AMZ_META_UNENCRYPTED_CONTENT_LENGTH);
    headers.remove(xhttp::AMZ_META_UNENCRYPTED_CONTENT_MD5);
}

// The names of the three request headers that carry an SSE-C customer key: the object's own and the copy
// source's.
pub(crate) struct CustomerKeyHeaders {
    algorithm: &'static str,
    key: &'static str,
    key_md5: &'static str,
}

pub(crate) const CUSTOMER_KEY_HEADERS: CustomerKeyHeaders = CustomerKeyHeaders {
    algorithm: xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_ALGORITHM,
    key: xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY,
    key_md5: xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY_MD5,
};

const COPY_SOURCE_KEY_HEADERS: CustomerKeyHeaders = CustomerKeyHeaders {
    algorithm: xhttp::AMZ_SERVER_SIDE_ENCRYPTION_COPY_CUSTOMER_ALGORITHM,
    key: xhttp::AMZ_SERVER_SIDE_ENCRYPTION_COPY_CUSTOMER_KEY,
    key_md5: xhttp::AMZ_SERVER_SIDE_ENCRYPTION_COPY_CUSTOMER_KEY_MD5,
};

impl CustomerKeyHeaders {
    // Whether the HTTP headers contain at least one of the three headers.
    pub fn is_requested(&self, headers: &http::HeaderMap) -> bool {
        [self.algorithm, self.key, self.key_md5].into_iter().any(|name| headers.contains_key(name))
    }

    // Parses the three headers and returns the client key on success.
    pub(crate) fn parse(&self, headers: &http::HeaderMap) -> Result<[u8; 32]> {
        if header_get(headers, self.algorithm) != xhttp::AMZ_ENCRYPTION_AES {
            return Err(anyhow::Error::new(SseError::InvalidCustomerAlgorithm));
        }
        let key_header = header_get(headers, self.key);
        if key_header == "" {
            return Err(anyhow::Error::new(SseError::MissingCustomerKey));
        }
        let key_md5_header = header_get(headers, self.key_md5);
        if key_md5_header == "" {
            return Err(anyhow::Error::new(SseError::MissingCustomerKeyMD5));
        }

        // The client key must be 256 bits long.
        let client_key: [u8; 32] = base64::engine::general_purpose::STANDARD
            .decode(key_header)
            .ok()
            .and_then(|key| key.try_into().ok())
            .ok_or(SseError::InvalidCustomerKey)?;
        let key_md5 = base64::engine::general_purpose::STANDARD.decode(key_md5_header).ok();
        if key_md5.as_deref() != Some(Md5::digest(client_key).as_slice()) {
            return Err(anyhow::Error::new(SseError::CustomerKeyMD5Mismatch));
        }
        Ok(client_key)
    }
}

// SSECopy represents AWS SSE-C for copy requests. It provides
// functionality to handle SSE-C copy requests.
pub static SSE_COPY: SsecCopy = SsecCopy {};

pub struct SsecCopy {}

impl SsecCopy {
    // IsRequested returns true if the HTTP headers contains
    // at least one SSE-C copy header. Regular SSE-C headers
    // are ignored.
    pub fn is_requested(&self, headers: &http::HeaderMap) -> bool {
        COPY_SOURCE_KEY_HEADERS.is_requested(headers)
    }

    // ParseHTTP parses the SSE-C copy headers and returns the SSE-C client key
    // on success. Regular SSE-C headers are ignored.
    pub fn parse_http(&self, headers: &http::HeaderMap) -> Result<[u8; 32]> {
        COPY_SOURCE_KEY_HEADERS.parse(headers)
    }
}
