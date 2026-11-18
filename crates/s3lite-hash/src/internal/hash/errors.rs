//! PORT OF go-src/internal/hash/errors.go (92 lines)
#![warn(unused_must_use)]
use crate::prelude::*;

use std::fmt;

// SHA256Mismatch - when content sha256 does not match with what was sent from client.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SHA256Mismatch {
    pub expected_sha256: String,
    pub calculated_sha256: String,
}

impl SHA256Mismatch {
    pub fn error(&self) -> String {
        "Bad sha256: Expected ".to_string() + &self.expected_sha256 + " does not match calculated " + &self.calculated_sha256
    }
}
impl fmt::Display for SHA256Mismatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.error())
    }
}
impl std::error::Error for SHA256Mismatch {}

// BadDigest - Content-MD5 you specified did not match what we received.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BadDigest {
    pub expected_md5: String,
    pub calculated_md5: String,
}

impl BadDigest {
    pub fn error(&self) -> String {
        "Bad digest: Expected ".to_string() + &self.expected_md5 + " does not match calculated " + &self.calculated_md5
    }
}
impl fmt::Display for BadDigest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.error())
    }
}
impl std::error::Error for BadDigest {}

// SizeTooSmall reader size too small
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SizeTooSmall {
    pub want: i64,
    pub got: i64,
}

impl SizeTooSmall {
    pub fn error(&self) -> String {
        format!("Size small: got {}, want {}", self.got, self.want)
    }
}
impl fmt::Display for SizeTooSmall {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.error())
    }
}
impl std::error::Error for SizeTooSmall {}

// SizeTooLarge reader size too large
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SizeTooLarge {
    pub want: i64,
    pub got: i64,
}

impl SizeTooLarge {
    pub fn error(&self) -> String {
        format!("Size large: got {}, want {}", self.got, self.want)
    }
}
impl fmt::Display for SizeTooLarge {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.error())
    }
}
impl std::error::Error for SizeTooLarge {}

// SizeMismatch error size mismatch
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SizeMismatch {
    pub want: i64,
    pub got: i64,
}

impl SizeMismatch {
    pub fn error(&self) -> String {
        format!("Size mismatch: got {}, want {}", self.got, self.want)
    }
}
impl fmt::Display for SizeMismatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.error())
    }
}
impl std::error::Error for SizeMismatch {}

// ChecksumMismatch - when content checksum does not match with what was sent from client.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChecksumMismatch {
    // Algorithm carries the requested checksum type (e.g. "CRC32") so API
    // error rendering can name it, matching S3's wording.
    pub algorithm: String,
    pub want: String,
    pub got: String,
}

impl ChecksumMismatch {
    pub fn error(&self) -> String {
        "Bad checksum: Want ".to_string() + &self.want + " does not match calculated " + &self.got
    }
}
impl fmt::Display for ChecksumMismatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.error())
    }
}
impl std::error::Error for ChecksumMismatch {}

// IsChecksumMismatch matches if 'err' is hash.ChecksumMismatch
pub fn is_checksum_mismatch(err: &Error) -> bool {
    // errors.As(err, &herr)
    s3lite_errkit::find::<_, ChecksumMismatch>(&err).is_some()
}
