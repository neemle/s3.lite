//! vendor shim `hex` (owner: G1) -- Go's `encoding/hex` (self-contained, no `hex` crate needed).
//! Callers use `hex::EncodeToString(&[u8]) -> String` and `hex::DecodeString(&str) -> Result<Vec<u8>>`;
//! lowercase `encode` / `decode` aliases mirror the `hex` crate for call sites written against it.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;
use crate::vendor::errors::SentinelErr;
use std::fmt;

pub const hextable: &[u8; 16] = b"0123456789abcdef";

/// hex.ErrLength
pub static ErrLength: SentinelErr = SentinelErr::new("encoding/hex: odd length hex string");

/// hex.InvalidByteError
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidByteError(pub u8);

impl fmt::Display for InvalidByteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let c = self.0 as char;
        write!(f, "encoding/hex: invalid byte: U+{:04X} {}", self.0 as u32, crate::vendor::strconv::QuoteRune(c))
    }
}
impl std::error::Error for InvalidByteError {}

/// hex.EncodedLen
pub fn EncodedLen(n: usize) -> usize {
    n * 2
}

/// hex.DecodedLen
pub fn DecodedLen(x: usize) -> usize {
    x / 2
}

/// hex.Encode: writes the hex of src into dst (len >= EncodedLen) and returns the byte count.
pub fn Encode(dst: &mut [u8], src: &[u8]) -> usize {
    let mut j = 0;
    for &v in src {
        dst[j] = hextable[(v >> 4) as usize];
        dst[j + 1] = hextable[(v & 0x0f) as usize];
        j += 2;
    }
    src.len() * 2
}

/// hex.AppendEncode
pub fn AppendEncode(mut dst: Vec<u8>, src: &[u8]) -> Vec<u8> {
    for &v in src {
        dst.push(hextable[(v >> 4) as usize]);
        dst.push(hextable[(v & 0x0f) as usize]);
    }
    dst
}

/// hex.EncodeToString
pub fn EncodeToString<T: AsRef<[u8]> + ?Sized>(src: &T) -> String {
    let src = src.as_ref();
    let mut s = String::with_capacity(src.len() * 2);
    for &v in src {
        s.push(hextable[(v >> 4) as usize] as char);
        s.push(hextable[(v & 0x0f) as usize] as char);
    }
    s
}

fn fromHexChar(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    }
}

/// hex.Decode: decodes src into dst (len >= DecodedLen) and returns the bytes written.
/// Like Go, on error the count is the number of bytes decoded before the error is reported via `Err`.
pub fn Decode(dst: &mut [u8], src: &[u8]) -> Result<usize> {
    let mut i = 0;
    let mut j = 1;
    while j < src.len() {
        let p = src[j - 1];
        let q = src[j];
        let a = match fromHexChar(p) {
            Some(a) => a,
            None => return Err(InvalidByteError(p).into()),
        };
        let b = match fromHexChar(q) {
            Some(b) => b,
            None => return Err(InvalidByteError(q).into()),
        };
        dst[i] = (a << 4) | b;
        i += 1;
        j += 2;
    }
    if src.len() % 2 == 1 {
        // Check for invalid char before reporting bad length.
        if fromHexChar(src[j - 1]).is_none() {
            return Err(InvalidByteError(src[j - 1]).into());
        }
        return Err(ErrLength.clone());
    }
    Ok(i)
}

/// hex.DecodeString
pub fn DecodeString<T: AsRef<[u8]> + ?Sized>(s: &T) -> Result<Vec<u8>> {
    let src = s.as_ref();
    let mut dst = vec![0u8; src.len() / 2];
    let n = Decode(&mut dst, src)?;
    dst.truncate(n);
    Ok(dst)
}

/// hex.AppendDecode
pub fn AppendDecode(mut dst: Vec<u8>, src: &[u8]) -> Result<Vec<u8>> {
    let mut buf = vec![0u8; src.len() / 2];
    let n = Decode(&mut buf, src)?;
    dst.extend_from_slice(&buf[..n]);
    Ok(dst)
}

/// `hex` crate style aliases.
pub fn encode<T: AsRef<[u8]> + ?Sized>(src: &T) -> String {
    EncodeToString(src)
}

pub fn decode<T: AsRef<[u8]> + ?Sized>(s: &T) -> Result<Vec<u8>> {
    DecodeString(s)
}

/// hex.Dump (canonical `hexdump -C` layout)
pub fn Dump(data: &[u8]) -> String {
    let mut out = String::new();
    for (row, chunk) in data.chunks(16).enumerate() {
        out.push_str(&format!("{:08x} ", row * 16));
        for i in 0..16 {
            if i == 8 {
                out.push(' ');
            }
            match chunk.get(i) {
                Some(b) => out.push_str(&format!(" {:02x}", b)),
                None => out.push_str("   "),
            }
        }
        out.push_str("  |");
        for &b in chunk {
            out.push(if (32..=126).contains(&b) { b as char } else { '.' });
        }
        out.push_str("|\n");
    }
    out
}
