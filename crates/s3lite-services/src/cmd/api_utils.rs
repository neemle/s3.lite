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

pub(crate) fn should_escape(c: u8) -> bool {
    if (b'A' <= c && c <= b'Z') || (b'a' <= c && c <= b'z') || (b'0' <= c && c <= b'9') {
        return false;
    }

    match c {
        b'-' | b'_' | b'.' | b'/' | b'*' => return false,
        _ => {}
    }
    true
}

// s3URLEncode is based on Golang's url.QueryEscape() code,
// while considering some S3 exceptions:
//   - Avoid encoding '/' and '*'
//   - Force encoding of '~'
pub(crate) fn s3_url_encode(text: &str) -> String {
    let (mut space_count, mut hex_count) = (0usize, 0usize);
    let sb = text.as_bytes();
    for i in 0..sb.len() {
        let c = sb[i];
        if should_escape(c) {
            if c == b' ' {
                space_count += 1;
            } else {
                hex_count += 1;
            }
        }
    }

    if space_count == 0 && hex_count == 0 {
        return text.to_string();
    }

    let buffer = [0u8; 64];
    let mut t: Vec<u8>;

    let required = sb.len() + 2 * hex_count;
    if required <= buffer.len() {
        t = buffer[..required].to_vec();
    } else {
        t = vec![0u8; required];
    }

    if hex_count == 0 {
        t[..sb.len()].copy_from_slice(sb);
        for i in 0..sb.len() {
            if sb[i] == b' ' {
                t[i] = b'+';
            }
        }
        return String::from_utf8_lossy(&t).into_owned();
    }

    let mut j = 0usize;
    for i in 0..sb.len() {
        let c = sb[i];
        if c == b' ' {
            t[j] = b'+';
            j += 1;
        } else if should_escape(c) {
            t[j] = b'%';
            t[j + 1] = b"0123456789ABCDEF"[(c >> 4) as usize];
            t[j + 2] = b"0123456789ABCDEF"[(c & 15) as usize];
            j += 3;
        } else {
            t[j] = sb[i];
            j += 1;
        }
    }
    String::from_utf8_lossy(&t).into_owned()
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
    let mut u = url::URL {
        host: request_head.host.clone(),
        path: pathx::join(&[SLASH_SEPARATOR, bucket, object]),
        scheme: proto,
        ..Default::default()
    };
    // If domain is set then we need to use bucket DNS style.
    for domain in domains.iter() {
        if request_head.host.starts_with(&format!("{}.{}", bucket, domain)) {
            u.path = pathx::join(&[SLASH_SEPARATOR, object]);
            break;
        }
    }
    u.string()
}
