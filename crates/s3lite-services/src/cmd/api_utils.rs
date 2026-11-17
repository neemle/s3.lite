//! The helpers of the S3 surface that outlived the old handlers: the listing limits, the URL encoding of names in listings
//! (`encoding-type=url`) and the location of a created object.
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use super::*;
use crate::domain::kernel::pathx;
use crate::internal::handlers;
use crate::prelude::*;
use crate::vendor::net_http as http;
use s3lite_urlkit as url;

pub const maxObjectList: i64 = 1000; // Limit number of objects in a listObjectsResponse/listObjectsVersionsResponse.
pub const maxDeleteList: i64 = 1000; // Limit number of objects deleted in a delete call.
pub const maxUploadsList: i64 = 1000; // Limit number of uploads in a listUploadsResponse.

pub fn shouldEscape(c: u8) -> bool {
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
pub fn s3URLEncode(s: &str) -> String {
    let (mut spaceCount, mut hexCount) = (0usize, 0usize);
    let sb = s.as_bytes();
    for i in 0..sb.len() {
        let c = sb[i];
        if shouldEscape(c) {
            if c == b' ' {
                spaceCount += 1;
            } else {
                hexCount += 1;
            }
        }
    }

    if spaceCount == 0 && hexCount == 0 {
        return s.to_string();
    }

    let mut buf = [0u8; 64];
    let mut t: Vec<u8>;

    let required = sb.len() + 2 * hexCount;
    if required <= buf.len() {
        t = buf[..required].to_vec();
    } else {
        t = vec![0u8; required];
    }

    if hexCount == 0 {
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
        } else if shouldEscape(c) {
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
pub fn s3EncodeName(name: &str, encodingType: &str) -> String {
    if encodingType.to_lowercase() == "url" {
        return s3URLEncode(name);
    }
    name.to_string()
}

// getObjectLocation gets the fully qualified URL of an object (`secure`: the server speaks TLS, for a request that carries no
// scheme of its own).
pub fn getObjectLocation(r: &http::Request, secure: bool, domains: &[String], bucket: &str, object: &str) -> String {
    // unit tests do not have host set.
    if r.Host == "" {
        return pathx::clean(&r.URL.Path);
    }
    let mut proto = handlers::GetSourceScheme(r);
    if proto == "" {
        proto = getURLScheme(secure);
    }
    let mut u = url::URL {
        Host: r.Host.clone(),
        Path: pathx::join(&[SlashSeparator, bucket, object]),
        Scheme: proto,
        ..Default::default()
    };
    // If domain is set then we need to use bucket DNS style.
    for domain in domains.iter() {
        if r.Host.starts_with(&format!("{}.{}", bucket, domain)) {
            u.Path = pathx::join(&[SlashSeparator, object]);
            break;
        }
    }
    u.String()
}
