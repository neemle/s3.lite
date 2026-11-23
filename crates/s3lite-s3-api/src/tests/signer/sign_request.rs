use s3lite_time::Timestamp;
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};

/// Minimal view of an HTTP request for signing. Header keys are canonical-case, values raw.
#[derive(Debug, Clone, Default)]
pub struct SignRequest {
    pub method: String,
    /// Host header value (default port already removed).
    pub host: String,
    /// URL path exactly as sent on the wire (already percent encoded).
    pub path: String,
    /// Query pairs (decoded key / value).
    pub query: Vec<(String, String)>,
    pub headers: Vec<(String, String)>,
}

impl SignRequest {
pub fn header(&self, key: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, value)| value.as_str())
    }

pub fn set_header(&mut self, key: &str, value: &str) {
        self.headers.retain(|(k, _)| !k.eq_ignore_ascii_case(key));
        self.headers.push((key.to_string(), value.to_string()));
    }
}
