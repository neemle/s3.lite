//! PORT OF go-src/internal/crypto/header.go (84 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::internal::http as xhttp;
use base64::Engine as _;
use md5::{Digest as _, Md5};

// h.Get(key) for an crate::vendor::net_http::Header (Go: http.Header.Get); returns "" if missing.
pub fn headerGet(h: &crate::vendor::net_http::Header, key: &str) -> String {
    h.Get(key)
}

// RemoveSensitiveHeaders removes confidential encryption
// information - e.g. the SSE-C key - from the HTTP headers.
// It has the same semantics as RemoveSensitiveEntries.
pub fn RemoveSensitiveHeaders(h: &mut crate::vendor::net_http::Header) {
    h.remove(xhttp::AmzServerSideEncryptionCustomerKey);
    h.remove(xhttp::AmzServerSideEncryptionCopyCustomerKey);
    h.remove(xhttp::AmzMetaUnencryptedContentLength);
    h.remove(xhttp::AmzMetaUnencryptedContentMD5);
}

// SSECopy represents AWS SSE-C for copy requests. It provides
// functionality to handle SSE-C copy requests.
pub static SSECopy: ssecCopy = ssecCopy {};

pub struct ssecCopy {}

impl ssecCopy {
    // IsRequested returns true if the HTTP headers contains
    // at least one SSE-C copy header. Regular SSE-C headers
    // are ignored.
    pub fn IsRequested(&self, h: &crate::vendor::net_http::Header) -> bool {
        if h.contains_key(xhttp::AmzServerSideEncryptionCopyCustomerAlgorithm) {
            return true;
        }
        if h.contains_key(xhttp::AmzServerSideEncryptionCopyCustomerKey) {
            return true;
        }
        if h.contains_key(xhttp::AmzServerSideEncryptionCopyCustomerKeyMD5) {
            return true;
        }
        false
    }

    // ParseHTTP parses the SSE-C copy headers and returns the SSE-C client key
    // on success. Regular SSE-C headers are ignored.
    pub fn ParseHTTP(&self, h: &crate::vendor::net_http::Header) -> Result<[u8; 32]> {
        let mut key = [0u8; 32];
        if headerGet(h, xhttp::AmzServerSideEncryptionCopyCustomerAlgorithm) != xhttp::AmzEncryptionAES {
            return Err(anyhow::Error::new(SseError::InvalidCustomerAlgorithm).into());
        }
        if headerGet(h, xhttp::AmzServerSideEncryptionCopyCustomerKey) == "" {
            return Err(anyhow::Error::new(SseError::MissingCustomerKey).into());
        }
        if headerGet(h, xhttp::AmzServerSideEncryptionCopyCustomerKeyMD5) == "" {
            return Err(anyhow::Error::new(SseError::MissingCustomerKeyMD5).into());
        }

        let clientKey = base64::engine::general_purpose::STANDARD.decode(headerGet(h, xhttp::AmzServerSideEncryptionCopyCustomerKey));
        let clientKey = match clientKey {
            Ok(k) if k.len() == 32 => k, // The client key must be 256 bits long
            _ => return Err(anyhow::Error::new(SseError::InvalidCustomerKey).into()),
        };
        let keyMD5 = base64::engine::general_purpose::STANDARD.decode(headerGet(h, xhttp::AmzServerSideEncryptionCopyCustomerKeyMD5));
        let md5Sum = Md5::digest(&clientKey);
        match keyMD5 {
            Ok(keyMD5) if md5Sum.as_slice() == keyMD5.as_slice() => {}
            _ => return Err(anyhow::Error::new(SseError::CustomerKeyMD5Mismatch).into()),
        }
        key.copy_from_slice(&clientKey);
        Ok(key)
    }
}
