//! PORT OF go-src/internal/crypto/header.go (84 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::internal::http as xhttp;
use md5::{Digest as _, Md5};

// h.Get(key) (Go: http.Header.Get): the first value of the header; "" if missing (or not visible ASCII).
pub(crate) fn header_get(h: &http::HeaderMap, key: &str) -> String {
    h.get(key).and_then(|v| v.to_str().ok()).unwrap_or("").to_string()
}

// RemoveSensitiveHeaders removes confidential encryption
// information - e.g. the SSE-C key - from the HTTP headers.
// It has the same semantics as RemoveSensitiveEntries.
pub fn remove_sensitive_headers(h: &mut http::HeaderMap) {
    h.remove(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY);
    h.remove(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_COPY_CUSTOMER_KEY);
    h.remove(xhttp::AMZ_META_UNENCRYPTED_CONTENT_LENGTH);
    h.remove(xhttp::AMZ_META_UNENCRYPTED_CONTENT_MD5);
}

// SSECopy represents AWS SSE-C for copy requests. It provides
// functionality to handle SSE-C copy requests.
pub static SSE_COPY: SsecCopy = SsecCopy {};

pub struct SsecCopy {}

impl SsecCopy {
    // IsRequested returns true if the HTTP headers contains
    // at least one SSE-C copy header. Regular SSE-C headers
    // are ignored.
    pub fn is_requested(&self, h: &http::HeaderMap) -> bool {
        if h.contains_key(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_COPY_CUSTOMER_ALGORITHM) {
            return true;
        }
        if h.contains_key(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_COPY_CUSTOMER_KEY) {
            return true;
        }
        if h.contains_key(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_COPY_CUSTOMER_KEY_MD5) {
            return true;
        }
        false
    }

    // ParseHTTP parses the SSE-C copy headers and returns the SSE-C client key
    // on success. Regular SSE-C headers are ignored.
    pub fn parse_http(&self, h: &http::HeaderMap) -> Result<[u8; 32]> {
        let mut key = [0u8; 32];
        if header_get(h, xhttp::AMZ_SERVER_SIDE_ENCRYPTION_COPY_CUSTOMER_ALGORITHM) != xhttp::AMZ_ENCRYPTION_AES {
            return Err(anyhow::Error::new(SseError::InvalidCustomerAlgorithm).into());
        }
        if header_get(h, xhttp::AMZ_SERVER_SIDE_ENCRYPTION_COPY_CUSTOMER_KEY) == "" {
            return Err(anyhow::Error::new(SseError::MissingCustomerKey).into());
        }
        if header_get(h, xhttp::AMZ_SERVER_SIDE_ENCRYPTION_COPY_CUSTOMER_KEY_MD5) == "" {
            return Err(anyhow::Error::new(SseError::MissingCustomerKeyMD5).into());
        }

        let client_key = base64::engine::general_purpose::STANDARD.decode(header_get(h, xhttp::AMZ_SERVER_SIDE_ENCRYPTION_COPY_CUSTOMER_KEY));
        let client_key = match client_key {
            Ok(k) if k.len() == 32 => k, // The client key must be 256 bits long
            _ => return Err(anyhow::Error::new(SseError::InvalidCustomerKey).into()),
        };
        let key_md5 = base64::engine::general_purpose::STANDARD.decode(header_get(h, xhttp::AMZ_SERVER_SIDE_ENCRYPTION_COPY_CUSTOMER_KEY_MD5));
        let md5_sum = Md5::digest(&client_key);
        match key_md5 {
            Ok(key_md5) if md5_sum.as_slice() == key_md5.as_slice() => {}
            _ => return Err(anyhow::Error::new(SseError::CustomerKeyMD5Mismatch).into()),
        }
        key.copy_from_slice(&client_key);
        Ok(key)
    }
}
