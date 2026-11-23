use s3lite_time::Timestamp;
use bytes::Bytes;
use std::collections::HashMap;
use crate::pkg::s3utils;
use crate::request::parse_header::format_rfc3339_nano;

/// Request description handed to [`ClientInner::execute`].
#[derive(Default, Clone)]
pub(in super::super) struct ReqMeta {
    pub bucket: String,
    pub object: String,
    pub query: Vec<(String, String)>,
    pub headers: Vec<(String, String)>,
    pub body: Bytes,
    /// base64 Content-MD5
    pub md5: String,
    /// hex SHA256 of the payload ("" = derive)
    pub sha256: String,
    /// send `UNSIGNED-PAYLOAD` instead of hashing / chunk-signing the body
    pub unsigned: bool,
}

impl ReqMeta {
pub(crate) fn new(bucket: &str, object: &str) -> ReqMeta {
        ReqMeta { bucket: bucket.to_string(), object: object.to_string(), ..Default::default() }
    }

pub(crate) fn query(mut self, key: &str, text: &str) -> ReqMeta {
        self.query.push((key.to_string(), text.to_string()));
        self
    }

/// `q` when `cond` holds.
    pub(crate) fn query_if(self, cond: bool, key: &str, text: &str) -> ReqMeta {
        if cond { self.query(key, text) } else { self }
    }

/// Sets a header (Go `Header.Set`: an earlier value of the same name is replaced; a request with the same header
    /// twice is refused by the S3 servers that parse headers into typed fields, e.g. a second Content-Type).
    pub(crate) fn header(mut self, key: &str, text: &str) -> ReqMeta {
        self.headers.retain(|(name, _)| !name.eq_ignore_ascii_case(key));
        self.headers.push((key.to_string(), text.to_string()));
        self
    }

/// `h` when `cond` holds.
    pub(crate) fn header_if(self, cond: bool, key: &str, text: &str) -> ReqMeta {
        if cond { self.header(key, text) } else { self }
    }

/// Sets a header to an RFC 3339 time unless the time is the zero time.
    pub(crate) fn header_time(self, key: &str, timestamp: &Timestamp) -> ReqMeta {
        self.header_if(!timestamp.is_zero(), key, &format_rfc3339_nano(timestamp))
    }

/// Adds the encryption headers of a server side encryption descriptor (no replacement of earlier headers).
    pub(crate) fn with_sse(mut self, sse: &Option<super::super::pkg::encrypt::ServerSide>) -> ReqMeta {
        if let Some(sse) = sse {
            sse.marshal_to(|k, value| self.headers.push((k.to_string(), value.to_string())));
        }
        self
    }

/// Sets an XML (or other small) body with its MD5 and SHA256.
    pub(crate) fn xml_body(mut self, body: Vec<u8>) -> ReqMeta {
        self.md5 = s3utils::sum_md5_base64(&body);
        self.sha256 = s3utils::sum_sha256_hex(&body);
        self.body = Bytes::from(body);
        self
    }

pub(crate) fn header_map(mut self, headers: &HashMap<String, Vec<String>>) -> ReqMeta {
        let mut keys: Vec<&String> = headers.keys().collect();
        keys.sort();
        for k in keys {
            self.headers.retain(|(name, _)| !name.eq_ignore_ascii_case(k));
            for value in headers[k].iter() {
                self.headers.push((k.clone(), value.clone()));
            }
        }
        self
    }
}
