//! PORT OF go-src/cmd/api-utils.go (119 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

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

// getHandlerName returns the name of the handler function. It takes the type
// name as a string to clean up the name retrieved via reflection. This function
// only works correctly when the type is present in the cmd package.
pub fn getHandlerName(f: crate::vendor::net_http::HandlerFunc, cmdType: &str) -> String {

    let mut name: String = f.Name(); // TODO(port): Go uses runtime.FuncForPC(reflect...).Name(); HandlerFunc carries its name here

    let packageName = format!("github.com/minio/minio/cmd.{}.", cmdType);
    if let Some(n) = name.strip_prefix(packageName.as_str()) {
        name = n.to_string();
    }
    if let Some(n) = name.strip_suffix("Handler-fm") {
        name = n.to_string();
    }
    if let Some(n) = name.strip_suffix("-fm") {
        name = n.to_string();
    }
    name
}
