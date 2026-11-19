//! Shared helpers: readers over byte vectors, io error classification, known digests.
use s3lite_hash::internal::hash::{AnyReader, PlainReader};
use std::io::{Cursor, Read};
use s3lite_ctx::Ctx;

pub const ABC_SHA256: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
pub const EMPTY_SHA256: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
pub const DIGITS: &[u8] = b"123456789";
pub const DIGITS_MD5: &str = "25f9e794323b453885f5181f1b624d0b";
pub const EMPTY_MD5: &str = "d41d8cd98f00b204e9800998ecf8427e";
pub const HELLO_MD5: &str = "5d41402abc4b2a76b9719d911017c592";
/// Check values of the catalogue of CRC parameters for "123456789", base64 of the big-endian value.
pub const DIGITS_CRC32_B64: &str = "y/Q5Jg==";
pub const DIGITS_CRC32C_B64: &str = "4waSgw==";
pub const DIGITS_CRC64NVME_B64: &str = "rosUhgp5mIg=";

/// A header map with the given (name, value) pairs; a repeated name appends.
pub fn headers(pairs: &[(&str, &str)]) -> http::HeaderMap {
    let mut header_map = http::HeaderMap::new();
    for (k, value) in pairs {
        header_map.append(http::HeaderName::from_bytes(k.as_bytes()).unwrap(), http::HeaderValue::from_str(value).unwrap());
    }
    header_map
}

pub fn ctx() -> Ctx {
    Ctx::background()
}

pub fn src(data: &[u8]) -> Box<dyn AnyReader> {
    Box::new(PlainReader(Box::new(Cursor::new(data.to_vec()))))
}

/// Reads to the end in 7 byte steps (odd step on purpose: it never lines up with block sizes).
pub fn read_all(read: &mut dyn Read) -> std::io::Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut buffer = [0u8; 7];
    loop {
        match read.read(&mut buffer)? {
            0 => return Ok(out),
            n => out.extend_from_slice(&buffer[..n]),
        }
    }
}

/// The typed cause carried inside an `io::Error` (the way the readers report verification failures).
pub fn cause<T: std::error::Error + 'static>(test_error: &std::io::Error) -> Option<&T> {
    test_error.get_ref().and_then(|inner| inner.downcast_ref::<T>())
}
