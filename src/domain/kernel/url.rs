//! silo-pkg shim `url` (owner: G5) -- github.com/pgsty/silo-pkg/v3/url
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;

fn unhex(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    }
}

fn unescape(s: &str, plusIsSpace: bool) -> Result<String> {
    let b = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'%' => {
                let h = if i + 1 < b.len() { unhex(b[i + 1]) } else { None };
                let l = if i + 2 < b.len() { unhex(b[i + 2]) } else { None };
                match (h, l) {
                    (Some(h), Some(l)) => {
                        out.push((h << 4) | l);
                        i += 3;
                    }
                    _ => {
                        let end = std::cmp::min(i + 3, b.len());
                        return Err(anyhow!("invalid URL escape {:?}", String::from_utf8_lossy(&b[i..end])));
                    }
                }
            }
            b'+' if plusIsSpace => {
                out.push(b' ');
                i += 1;
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    Ok(String::from_utf8_lossy(&out).into_owned())
}

/// QueryUnescape does the inverse transformation of QueryEscape, converting each 3-byte
/// encoded substring of the form "%AB" into the hex-decoded byte 0xAB. It also converts '+' into ' ' (space).
pub fn QueryUnescape(s: &str) -> Result<String> {
    unescape(s, true)
}

/// PathUnescape is like QueryUnescape but does not convert '+' to space.
pub fn PathUnescape(s: &str) -> Result<String> {
    unescape(s, false)
}

fn escape(s: &str, shouldEscape: impl Fn(u8) -> bool, spaceAsPlus: bool) -> String {
    let mut out = String::with_capacity(s.len());
    for &c in s.as_bytes() {
        if c == b' ' && spaceAsPlus {
            out.push('+');
        } else if shouldEscape(c) {
            out.push_str(&format!("%{:02X}", c));
        } else {
            out.push(c as char);
        }
    }
    out
}

fn unreserved(c: u8) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.' | b'~')
}

/// QueryEscape escapes the string so it can be safely placed inside a URL query.
pub fn QueryEscape(s: &str) -> String {
    escape(s, |c| !unreserved(c), true)
}

/// PathEscape escapes the string so it can be safely placed inside a URL path segment.
pub fn PathEscape(s: &str) -> String {
    escape(s, |c| !(unreserved(c) || matches!(c, b'$' | b'&' | b'+' | b'=' | b':' | b'@')), false)
}
