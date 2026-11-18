//! The helpers of the S3 surface that outlived the old handlers: the listing limits, the URL encoding of names in listings
//! (`encoding-type=url`) and the location of a created object.
#![warn(unused_must_use)]
use super::*;
use crate::domain::kernel::pathx;
use crate::internal::handlers;
use s3lite_urlkit as url;

pub const MAX_OBJECT_LIST: i64 = 1000; // Limit number of objects in a listObjectsResponse/listObjectsVersionsResponse.
pub(crate) const MAX_DELETE_LIST: i64 = 1000; // Limit number of objects deleted in a delete call.
pub const MAX_UPLOADS_LIST: i64 = 1000; // Limit number of uploads in a listUploadsResponse.

pub(crate) fn should_escape(byte: u8) -> bool {
    !(byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'/' | b'*'))
}

// s3URLEncode is based on Golang's url.QueryEscape() code,
// while considering some S3 exceptions:
//   - Avoid encoding '/' and '*'
//   - Force encoding of '~'
pub(crate) fn s3_url_encode(text: &str) -> String {
    const HEX_DIGITS: &[u8; 16] = b"0123456789ABCDEF";
    let mut encoded: Vec<u8> = Vec::with_capacity(text.len());
    for &byte in text.as_bytes() {
        if byte == b' ' {
            encoded.push(b'+');
        } else if should_escape(byte) {
            encoded.extend_from_slice(&[b'%', HEX_DIGITS[(byte >> 4) as usize], HEX_DIGITS[(byte & 15) as usize]]);
        } else {
            encoded.push(byte);
        }
    }
    String::from_utf8_lossy(&encoded).into_owned()
}

// s3EncodeName encodes string in response when encodingType is specified in AWS S3 requests.
pub fn s3_encode_name(name: &str, encoding_type: &str) -> String {
    if encoding_type.to_lowercase() == "url" {
        return s3_url_encode(name);
    }
    name.to_string()
}

// getObjectLocation gets the fully qualified URL of an object (`secure`: the server speaks TLS, for a request that carries no
// scheme of its own).
pub fn get_object_location(request_head: &ReqHead, secure: bool, domains: &[String], bucket: &str, object: &str) -> String {
    // unit tests do not have host set.
    if request_head.host == "" {
        return pathx::clean(&request_head.url.path);
    }
    let mut proto = handlers::get_source_scheme(&request_head.source());
    if proto == "" {
        proto = get_url_scheme(secure);
    }
    let mut location = url::URL {
        host: request_head.host.clone(),
        path: pathx::join(&[SLASH_SEPARATOR, bucket, object]),
        scheme: proto,
        ..Default::default()
    };
    // If domain is set then we need to use bucket DNS style.
    for domain in domains.iter() {
        if request_head.host.starts_with(&format!("{}.{}", bucket, domain)) {
            location.path = pathx::join(&[SLASH_SEPARATOR, object]);
            break;
        }
    }
    location.string()
}
