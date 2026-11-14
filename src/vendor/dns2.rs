//! vendor shim `dns2` (owner: G4) -- stand-in for github.com/miekg/dns (domain-name helpers).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;
use crate::vendor::errors::SentinelErr;

pub static ErrFqdn: SentinelErr = SentinelErr::new("domain must be fully qualified");
pub static ErrRdata: SentinelErr = SentinelErr::new("bad rdata");
pub static ErrBuf: SentinelErr = SentinelErr::new("buffer size too small");

/// IsFqdn checks if a domain name is fully qualified.
pub fn IsFqdn(s: &str) -> bool {
    let b = s.as_bytes();
    let l = b.len();
    if l == 0 || b[l - 1] != b'.' {
        return false;
    }
    if l == 1 {
        return true;
    }
    // Check for escaped trailing dot: an odd number of backslashes before the dot.
    let mut i = l - 1;
    let mut esc = 0;
    while i > 0 && b[i - 1] == b'\\' {
        esc += 1;
        i -= 1;
    }
    esc % 2 == 0
}

/// Fqdn return the fully qualified domain name from s.
/// If s is already fully qualified, it behaves as the identity function.
pub fn Fqdn(s: &str) -> String {
    if IsFqdn(s) {
        s.to_string()
    } else {
        format!("{}.", s)
    }
}

fn isDDD(b: &[u8]) -> bool {
    b.len() >= 3 && b[0].is_ascii_digit() && b[1].is_ascii_digit() && b[2].is_ascii_digit()
}

fn dddToByte(b: &[u8]) -> u8 {
    (b[0] - b'0').wrapping_mul(100).wrapping_add((b[1] - b'0').wrapping_mul(10)).wrapping_add(b[2] - b'0')
}

// Mirrors packDomainName with msg == nil (lenmsg == 256), compression disabled.
// Returns (labels, error).
fn packDomainName(s: &str) -> std::result::Result<usize, &'static SentinelErr> {
    let lenmsg: usize = 256;
    let src = s.as_bytes();
    if src.len() == 0 {
        return Ok(0);
    }
    // Root label is special.
    if s == "." {
        return Ok(0);
    }
    let mut off: usize = 0;
    let mut labels: usize = 0;
    let mut labelLen: usize = 0;
    let mut wasDot = false;
    let mut i = 0;
    while i < src.len() {
        let c = src[i];
        match c {
            b'\\' => {
                if off + 1 > lenmsg {
                    return Err(&ErrBuf);
                }
                if i + 1 < src.len() && isDDD(&src[i + 1..]) {
                    i += 3;
                } else {
                    i += 1;
                }
                labelLen += 1;
                wasDot = false;
            }
            b'.' => {
                if wasDot {
                    // two dots back to back is not legal
                    return Err(&ErrRdata);
                }
                wasDot = true;
                if labelLen >= 1 << 6 {
                    // top two bits of length must be clear
                    return Err(&ErrRdata);
                }
                if off + 1 + labelLen > lenmsg {
                    return Err(&ErrBuf);
                }
                off += 1 + labelLen;
                labels += 1;
                labelLen = 0;
            }
            _ => {
                wasDot = false;
                labelLen += 1;
            }
        }
        i += 1;
    }
    // A non fully qualified name has a trailing label that is still pending;
    // it is considered valid and counted in the number of labels.
    if labelLen > 0 {
        if labelLen >= 1 << 6 {
            return Err(&ErrRdata);
        }
        if off + 1 + labelLen > lenmsg {
            return Err(&ErrBuf);
        }
        off += 1 + labelLen;
        labels += 1;
    }
    Ok(labels)
}

/// IsDomainName checks if s is a valid domain name, it returns the number of
/// labels and true, when a domain name is valid. Note that non fully qualified
/// domain name is considered valid, in this case the last label is counted in
/// the number of labels. When false is returned the number of labels is not
/// defined. Also note that this function is extremely liberal; it only checks
/// the label length and total length.
pub fn IsDomainName(s: &str) -> (usize, bool) {
    match packDomainName(s) {
        Ok(labels) => (labels, true),
        Err(_) => (0, false),
    }
}
